"""Offline checks for the experimental runner's dispatch gate."""

from concurrent.futures import ThreadPoolExecutor
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
from runpy import run_path
from threading import Barrier, Event, Thread
from time import monotonic

import pytest
from forgemesh.pilot import Pilot

gate = run_path(str(Path(__file__).resolve().parents[1] / "docs/nexus-pilot/rehearsals/trial-budget.py"))
Budget, NoAction, Refused, Usage = (gate[name] for name in ("Budget", "NoAction", "Refused", "Usage"))


def never(*args):
    pytest.fail("a refused call was dispatched")


def reply(*args):
    return "ok", Usage(100, 20, cached=80, reasoning=10)


@pytest.mark.parametrize("arm, workers", [("solo", 1), ("independent", 2), ("nexus", 2)])
def test_frozen_attempt_partitions_under_contention(arm, workers):
    budget = Budget(workers)
    entered = Barrier(workers + 1, timeout=5)
    finish = Event()

    def send(deadline, stop):
        entered.wait()
        assert finish.wait(5)
        return reply()

    with ThreadPoolExecutor(max_workers=workers) as pool:
        first = [pool.submit(budget.model, worker, 1000, send) for worker in range(workers)]
        try:
            entered.wait()
            for worker in range(workers):
                with pytest.raises(Refused, match="in_flight"):
                    budget.model(worker, 1000, never)
        finally:
            finish.set()
        assert [task.result() for task in first] == ["ok"] * workers

    for worker in range(workers):
        # One conclusively zero-charge failed response; the retry is a separate attempt.
        assert budget.model(worker, 200, lambda *_: ("429", Usage(0, 0))) == "429"
        for _ in range(12 // workers - 2):
            assert budget.model(worker, 200, reply) == "ok"
        with pytest.raises(Refused, match="request_limit"):
            budget.model(worker, 200, never)

        def failed_tool(*args):
            raise ValueError("denied by tool")

        with pytest.raises(ValueError, match="denied by tool"):
            budget.tool(worker, failed_tool)
        for _ in range(24 // workers - 1):
            assert budget.tool(worker, lambda *_: "fixture") == "fixture"
        with pytest.raises(Refused, match="tool_limit"):
            budget.tool(worker, never)
    assert sum(w["requests"] for w in budget.snapshot()) == 12
    assert sum(w["tools"] for w in budget.snapshot()) == 24
    assert sum(w["tokens"] for w in budget.snapshot()) == (12 - workers) * 120


@pytest.mark.parametrize("workers", [1, 2])
def test_reservation_uses_input_plus_output_without_borrowing_or_double_counting(workers):
    budget = Budget(workers)
    cap = 64000 // workers
    with pytest.raises(Refused, match="token_limit"):
        budget.model(0, cap + 1, never)
    assert budget.model(0, cap, lambda *_: ("first", Usage(cap - 120, 1, cached=200))) == "first"
    with pytest.raises(Refused, match="token_limit"):
        budget.model(0, 120, never)
    assert budget.model(0, 119, lambda *_: ("last", Usage(100, 19, cached=80, reasoning=10))) == "last"
    with pytest.raises(Refused, match="token_limit"):
        budget.model(0, 1, never)
    assert budget.snapshot()[0] == {"requests": 2, "tools": 0, "tokens": cap, "unknown": 0}


@pytest.mark.parametrize("usage, reason, tokens, unknown", [
    (None, "unknown_usage", 0, 1),
    (Usage(10, 3, cached=11), "unknown_usage", 0, 1),
    (Usage(10, 3, reasoning=4), "unknown_usage", 0, 1),
    (Usage(10, -1), "unknown_usage", 0, 1),
    (Usage(199, 2), "usage_over_bound", 201, 0),
])
def test_unverifiable_or_excess_usage_stops_the_whole_arm(usage, reason, tokens, unknown):
    budget = Budget(2)
    with pytest.raises(Refused, match=reason):
        budget.model(0, 200, lambda *_: ("not accepted", usage))
    with pytest.raises(Refused, match=reason):
        budget.model(1, 200, never)
    with pytest.raises(Refused, match=reason):
        budget.tool(1, never)
    assert budget.snapshot()[0] == {"requests": 1, "tools": 0, "tokens": tokens, "unknown": unknown}


def test_transport_failure_charges_an_attempt_and_prevents_retry():
    budget = Budget(1)

    def lost(*args):
        raise TimeoutError("response lost")

    with pytest.raises(TimeoutError, match="response lost"):
        budget.model(0, 200, lost)
    with pytest.raises(Refused, match="unknown_usage"):
        budget.model(0, 200, never)
    assert budget.snapshot()[0] == {"requests": 1, "tools": 0, "tokens": 0, "unknown": 1}


@pytest.mark.parametrize("cancel", [False, True])
def test_late_or_cancelled_output_is_not_accepted_but_usage_is_kept(cancel):
    now = [10.0]
    budget = Budget(2, clock=lambda: now[0])

    def slow(deadline, stop):
        assert deadline == 910.0 and not stop.is_set()
        if cancel:
            budget.cancel()
            assert stop.is_set()
        else:
            now[0] = deadline
        return reply()

    reason = "cancelled" if cancel else "deadline"
    with pytest.raises(Refused, match=reason):
        budget.model(0, 200, slow)
    with pytest.raises(Refused, match=reason):
        budget.model(1, 200, never)
    with pytest.raises(Refused, match=reason):
        budget.tool(1, never)
    assert budget.snapshot()[0] == {"requests": 1, "tools": 0, "tokens": 120, "unknown": 0}


def test_in_flight_tool_result_after_deadline_is_discarded():
    now = [0.0]
    budget = Budget(1, clock=lambda: now[0])

    def slow(deadline, stop):
        now[0] = deadline
        return "do not use"

    with pytest.raises(Refused, match="deadline"):
        budget.tool(0, slow)
    assert budget.snapshot()[0]["tools"] == 1


def test_concurrent_tools_cannot_both_take_the_same_last_slot():
    budget = Budget(2)
    for _ in range(11):
        budget.tool(0, lambda *_: None)
    ready = Barrier(2, timeout=5)

    def contender():
        ready.wait()
        try:
            return budget.tool(0, lambda *_: "ran")
        except Refused as exc:
            return str(exc)

    with ThreadPoolExecutor(max_workers=2) as pool:
        attempts = [pool.submit(contender) for _ in range(2)]
        assert sorted(task.result() for task in attempts) == ["ran", "tool_limit"]
    assert budget.snapshot()[0]["tools"] == 12


def test_unknown_usage_signals_other_in_flight_worker_and_discards_its_output():
    budget = Budget(2)
    entered = Event()

    def second_worker(deadline, stop):
        entered.set()
        assert stop.wait(5)
        return reply()

    with ThreadPoolExecutor(max_workers=1) as pool:
        pending = pool.submit(budget.model, 1, 200, second_worker)
        assert entered.wait(5)
        with pytest.raises(Refused, match="unknown_usage"):
            budget.model(0, 200, lambda *_: ("unknown", None))
        with pytest.raises(Refused, match="unknown_usage"):
            pending.result(timeout=5)
    assert budget.snapshot()[1] == {"requests": 1, "tools": 0, "tokens": 120, "unknown": 0}


@pytest.mark.parametrize("arm, workers", [("solo", 1), ("independent", 2), ("nexus", 2)])
def test_same_action_loop_scopes_reads_and_keeps_private_outputs(tmp_path, arm, workers):
    run_arm = gate["run_arm"]
    base = "a" * 40
    tasks = [dict(task="guide", issue=101, title="Guide", paths=["guide.md"]),
             dict(task="build", issue=102, title="Build", paths=["build.md"])]
    ledger = None
    credentials = []
    if arm == "nexus":
        ledger = Pilot(tmp_path / "pilot.db")
        ledger.initialize("example/project", publication_limit=0, active_limit=2, lease_seconds=900)
        for task in tasks:
            ledger.add_task(base=base, **task)
        credentials = [ledger.enroll(f"worker-{i}", f"owner-{i}", "contributor") for i in range(workers)]
    sources = {"guide.md": "fixture guide", "build.md": "fixture build", "secret": "not in scope"}
    begun = Barrier(workers, timeout=5)
    picked = Barrier(workers, timeout=5)

    def prepare(worker, history):
        step = len(history) - 1
        row = history[-1] if step == 0 else history[-1]["result"]
        if step == 0:
            assert row == {"base": base, "tasks": tasks}

        def send(deadline, stop):
            if step == 0:
                begun.wait()
            if step == 1:
                picked.wait()
            if step == 0:
                action = {"op": "start", "task": "guide"}
            elif history[1]["result"] == {"error": "busy"}:
                action = {1: {"op": "discover"}, 2: {"op": "start", "task": "build"},
                          3: {"op": "read", "path": "build.md", "first": 2, "last": 2},
                          4: {"op": "submit", "report": "build"},
                          5: {"op": "stop"}}[step]
                if step == 2:
                    assert [item["id"] for item in row["tasks"]] == ["build"]
                if step == 4:
                    assert row == {"first": 2, "last": 2, "lines": 3, "text": "fixture build"}
            elif step == 1:
                action = {"op": "read", "path": "secret", "first": 1, "last": 1}
            elif step == 2:
                assert row == {"error": "out_of_scope"}
                action = {"op": "read", "path": "guide.md", "first": 1, "last": 1}
            elif step == 3:
                assert row == {"first": 1, "last": 1, "lines": 1, "text": "fixture guide"}
                action = {"op": "submit", "report": "é" * 1025}
            elif step == 4:
                assert row == {"error": "invalid_report"}
                action = {"op": "submit", "report": "é" * 1024}
            else:
                assert set(row) == {"digest"}
                action = {"op": "stop"}
            return action, Usage(100, 20)

        return 200, send

    sources["build.md"] = "first\nfixture build\nthird\n"
    reports, counters, stops, traces, _ = run_arm(base, tasks, sources, workers, prepare, ledger=ledger, credentials=credentials)
    assert all(len(rows) == 1 for rows in reports)
    assert sorted(rows[0]["task"] for rows in reports) == (["guide"] * workers if ledger is None else ["build", "guide"])
    if ledger is not None:
        events = [item["event"] for item in ledger.audit()]
        assert events.count("claimed") == events.count("submitted") == 2 and "authorized" not in events
    assert [row["requests"] for row in counters] == [6] * workers
    assert [row["tools"] for row in counters] == [5] * workers
    assert stops == ["model_stop"] * workers
    assert sorted(event["started"] for trace in traces for event in trace if "started" in event) == (
        ["guide"] * workers if ledger is None else ["build", "guide"])
    assert sum(event.get("error") == "busy" for trace in traces for event in trace) == (ledger is not None)


def test_late_ledger_receipt_is_retained_but_report_is_not_offered_for_review(tmp_path, monkeypatch):
    now = [0.0]
    base = "a" * 40
    tasks = [dict(task="guide", issue=101, title="Guide", paths=["guide.md"])]
    ledger = Pilot(tmp_path / "pilot.db")
    ledger.initialize("example/project", publication_limit=0, active_limit=2, lease_seconds=900)
    ledger.add_task(base=base, **tasks[0])
    credentials = [ledger.enroll(f"worker-{i}", f"owner-{i}", "contributor") for i in range(2)]
    submit = ledger.submit

    def late_submit(*args):
        digest = submit(*args)
        now[0] = 900.0
        return digest

    monkeypatch.setattr(ledger, "submit", late_submit)

    def prepare(worker, history):
        action = ({"op": "stop"} if worker else
                  ({"op": "start", "task": "guide"} if len(history) == 1 else {"op": "submit", "report": "fixture"}))
        return 200, lambda *_: (action, Usage(100, 20))

    reports, counters, stops, traces, _ = gate["run_arm"](base, tasks, {"guide.md": "fixture"}, 2, prepare,
                                                          ledger=ledger, credentials=credentials, clock=lambda: now[0])
    assert reports == [[], []]
    assert stops[0] == "deadline" and counters[0]["tools"] == 2
    assert traces[0][-1] == {"op": "submit", "error": "deadline"}
    assert "submitted" in [item["event"] for item in ledger.audit()]


def test_read_ranges_fail_closed_and_count_refusals():
    errors = [
        ({"op": "read", "path": "guide.md", "first": 1, "last": 1}, "out_of_scope"),
        ({"op": "start", "task": "guide"}, None),
        ({"op": "read", "path": "guide.md", "first": True, "last": 2}, "invalid_range"),
        ({"op": "read", "path": "guide.md", "first": 1, "last": 0}, "invalid_range"),
        ({"op": "read", "path": "guide.md", "first": 1, "last": 129}, "invalid_range"),
        ({"op": "read", "path": "guide.md", "first": 3, "last": 3}, "invalid_range"),
        ({"op": "read", "path": "guide.md", "first": 2, "last": 2}, "read_too_large"),
        ({"op": "stop"}, None),
    ]

    def prepare(worker, history):
        step = len(history) - 1
        if step and errors[step - 1][1]:
            assert history[-1]["result"]["error"] == errors[step - 1][1]
            if errors[step - 1][1] == "invalid_range":
                assert history[-1]["result"]["lines"] == 2
        return 200, lambda *_: (errors[step][0], Usage(100, 20))

    tasks = [dict(task="guide", paths=["guide.md"])]
    reports, counters, stops, _, _ = gate["run_arm"]("a" * 40, tasks, {"guide.md": "first\n" + "é" * 4097}, 1, prepare)
    assert reports == [[]] and stops == ["model_stop"]
    assert counters[0]["tools"] == 7


def test_runner_preserves_partial_reports_when_model_response_is_lost():
    actions = iter([{"op": "start", "task": "guide"}, {"op": "submit", "report": "fixture"}, None])

    def lost(*args):
        raise TimeoutError("transport lost the response")

    def prepare(worker, history):
        action = next(actions)
        return 200, (lost if action is None else lambda *_: (action, Usage(100, 20)))

    tasks = [dict(task="guide", paths=["guide.md"])]
    reports, counters, stops, traces, _ = gate["run_arm"]("a" * 40, tasks, {"guide.md": "fixture"}, 1, prepare)
    assert reports[0][0]["report"] == "fixture"
    assert counters == [{"requests": 3, "tools": 2, "tokens": 240, "unknown": 1}]
    assert stops == ["unknown_usage"] and traces[0][-1] == {"op": "model", "error": "unknown_usage"}


def test_arm_returns_usage_from_the_completed_workers_even_after_other_worker_loses_response():
    recorded = Event()

    def prepare(worker, history):
        if worker == 0 and len(history) == 1:
            return 200, lambda *_: ({"op": "start", "task": "guide"}, Usage(100, 20, cached=10, reasoning=5))
        if worker == 0:
            recorded.set()
            return 200, lambda *_: ({"op": "stop"}, Usage(25, 5))

        def lost(*_):
            assert recorded.wait(2)
            return None, None

        return 200, lost

    tasks = [dict(task="guide", paths=["guide.md"])]
    _, counters, _, _, usage = gate["run_arm"]("a" * 40, tasks, {"guide.md": "fixture"}, 2, prepare)
    assert usage[0].input >= 100 and usage[0].output >= 20
    assert usage[0].cached == 10 and usage[0].reasoning == 5
    assert usage[0].total() == counters[0]["tokens"]
    assert usage[1] == Usage(0, 0) and counters[1]["unknown"] == 1


def test_next_request_gets_only_its_own_action_and_result():
    def prepare(worker, history):
        if len(history) == 1:
            action = {"op": "start", "task": "guide"}
        else:
            assert history[-1] == {"action": {"op": "start", "task": "guide"}, "result": {"started": "guide"}}
            action = {"op": "stop"}
        return 200, lambda *_: (action, Usage(100, 20))

    tasks = [dict(task="guide", paths=["guide.md"])]
    reports, counters, stops, _, _ = gate["run_arm"]("a" * 40, tasks, {"guide.md": "fixture"}, 2, prepare)
    assert reports == [[], []] and stops == ["model_stop", "model_stop"]
    assert [w["requests"] for w in counters] == [2, 2]


def test_adapter_context_refusal_is_not_counted_as_a_tool_call():
    def prepare(worker, history):
        return 4096, lambda *_: (NoAction("prompt_too_large"), Usage(0, 0))

    reports, counters, stops, traces, _ = gate["run_arm"]("a" * 40, [], {}, 1, prepare)
    assert reports == [[]] and stops == ["prompt_too_large"]
    assert counters == [{"requests": 1, "tools": 0, "tokens": 0, "unknown": 0}]
    assert traces == [[{"op": "model", "error": "prompt_too_large"}]]


@pytest.mark.parametrize("mode", ["ok", "native", "bad_template", "native_oversize", "native_large_slot", "missing", "mismatch", "truncated",
                                  "expired", "oversize", "slow", "cancelled"])
def test_loopback_adapter_reserves_a_slot_and_requires_complete_usage(mode):
    with pytest.raises(ValueError):
        gate["prepare_llama"](1, "x", sampling={"temperature": 0, "n_predict": 9})
    with pytest.raises(ValueError):
        gate["prepare_llama"](1, "x", slot=768)
    wire = []
    entered, release, stop = Event(), Event(), Event()

    class Fixture(BaseHTTPRequestHandler):
        def do_POST(self):
            data = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            wire.append((self.path, data))
            if self.path == "/apply-template":
                payload = {"prompt": [] if mode == "bad_template" else "[INST]Synthetic prompt.[/INST]"}
            elif self.path == "/tokenize":
                payload = {"tokens": [11] * 3328 if mode in ("oversize", "native_oversize", "native_large_slot")
                           else [11, 22, 33]}
            else:
                payload = {"content": '{"op":"stop"}', "tokens_evaluated": 3,
                           "tokens_predicted": 4, "truncated": False}
                if mode == "missing":
                    del payload["tokens_predicted"]
                if mode == "mismatch":
                    payload["tokens_evaluated"] = 2
                if mode == "truncated":
                    payload["truncated"] = True
            self.send_response(200)
            self.end_headers()
            if self.path == "/completion" and mode in ("slow", "cancelled"):
                self.wfile.write(b"{")
                entered.set()
                release.wait(5)
                return
            self.wfile.write(json.dumps(payload).encode())

        def log_message(self, *args):
            pass

    with ThreadingHTTPServer(("127.0.0.1", 0), Fixture) as server:
        serving = Thread(target=server.serve_forever, kwargs={"poll_interval": 0.02})
        serving.start()
        try:
            native = mode in ("native", "bad_template", "native_oversize", "native_large_slot")
            options = {"native_template": True} if native else {}
            sampling = {"temperature": 0}
            if mode == "native_large_slot":
                sampling = {"temperature": 0.7, "seed": 3}
                options |= {"slot": 8192, "sampling": sampling}
            bound, send = gate["prepare_llama"](server.server_port, "Synthetic prompt.", **options)
            assert bound == options.get("slot", 4096) and wire == []
            deadline = monotonic() + (-1 if mode == "expired" else 3)
            if native:
                expected = [("/apply-template", {"messages": [{"role": "user", "content": "Synthetic prompt."}]})]
                outcome = send(deadline, stop)
                if mode == "bad_template":
                    assert outcome == (NoAction("invalid_template"), Usage(0, 0))
                else:
                    expected.append(("/tokenize", {"content": "[INST]Synthetic prompt.[/INST]", "parse_special": True,
                                                    "add_special": True}))
                    if mode == "native_oversize":
                        assert outcome == (NoAction("prompt_too_large"), Usage(0, 0))
                    else:
                        tokens = [11] * 3328 if mode == "native_large_slot" else [11, 22, 33]
                        assert outcome == (({"op": "stop"}, Usage(3, 4)) if mode == "native"
                                           else (None, None))  # the fixture reports 3 evaluated, not 3,328
                        expected.append(("/completion", {"prompt": tokens, "n_predict": 768, "n_cmpl": 1,
                                                         "cache_prompt": False, "stream": False,
                                                         "json_schema": {"type": "object"}} | sampling))
                assert wire == expected
                return
            if mode == "expired":
                with pytest.raises(TimeoutError):
                    send(deadline, Event())
                assert wire == []
                return
            if mode == "oversize":
                assert send(deadline, stop) == (NoAction("prompt_too_large"), Usage(0, 0))
                assert [path for path, _ in wire] == ["/tokenize"]
                return
            if mode in ("slow", "cancelled"):
                with ThreadPoolExecutor(max_workers=1) as pool:
                    end = monotonic() + (0.4 if mode == "slow" else 5)
                    pending = pool.submit(send, end, stop)
                    assert entered.wait(1)
                    if mode == "cancelled":
                        stop.set()
                    with pytest.raises(OSError):
                        pending.result(timeout=1)
                assert not release.is_set()
                assert [path for path, _ in wire] == ["/tokenize", "/completion"]
                return
            budget = Budget(1)
            if mode in ("ok", "truncated"):
                assert budget.model(0, bound, send) == ({"op": "stop"} if mode == "ok" else NoAction("truncated"))
                assert budget.snapshot()[0]["tokens"] == 7
            else:
                with pytest.raises(Refused, match="unknown_usage"):
                    budget.model(0, bound, send)
                assert budget.snapshot()[0]["unknown"] == 1
            assert [path for path, _ in wire] == ["/tokenize", "/completion"]
            assert wire[0][1] == {"content": "Synthetic prompt.", "parse_special": False, "add_special": True}
            assert wire[1][1]["prompt"] == [11, 22, 33]
            assert wire[1][1]["n_predict"] == 768 and wire[1][1]["n_cmpl"] == 1
            assert wire[1][1]["cache_prompt"] is False and wire[1][1]["stream"] is False
            assert wire[1][1]["json_schema"] == {"type": "object"}
        finally:
            release.set()
            server.shutdown()
            serving.join()


@pytest.mark.parametrize("workers", [1, 2])
def test_loopback_adapter_cannot_dispatch_beyond_the_worker_partition(workers):
    # Raw HTTP observations, independent of the runner's counters.
    sent = []
    simultaneous = Barrier(workers, timeout=4)

    class Fixture(BaseHTTPRequestHandler):
        def do_POST(self):
            body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            if self.path == "/tokenize":
                worker, step = map(int, body["content"].split(":"))
                data = {"tokens": [worker + 1, step + 10]}
            else:
                assert self.path == "/completion"
                worker, step = body["prompt"]
                if step == 10:
                    simultaneous.wait()
                sent.append((worker, step))
                data = {"tokens_evaluated": 2, "tokens_predicted": 8, "truncated": False,
                        "content": '{"op":"read","path":"out-of-scope","first":1,"last":1}'}
            self.send_response(200)
            self.end_headers()
            self.wfile.write(json.dumps(data).encode())

        def log_message(self, *args):
            pass

    with ThreadingHTTPServer(("127.0.0.1", 0), Fixture) as server:
        serving = Thread(target=server.serve_forever, kwargs={"poll_interval": 0.02})
        serving.start()
        try:
            def prepare(worker, history):
                return gate["prepare_llama"](server.server_port, f"{worker}:{len(history) - 1}")

            reports, counters, stops, traces, _ = gate["run_arm"]("a" * 40, [], {}, workers, prepare)
        finally:
            server.shutdown()
            serving.join()
    partition = 12 // workers
    assert sorted(sent) == [(i + 1, step + 10) for i in range(workers) for step in range(partition)]
    assert reports == [[]] * workers and stops == ["request_limit"] * workers
    assert counters == [{"requests": partition, "tools": partition, "tokens": 10 * partition, "unknown": 0}] * workers
    assert all(trace.count({"op": "read", "error": "out_of_scope"}) == partition for trace in traces)


def test_loopback_adapter_waits_for_usage_past_the_connect_timeout():
    class SlowResponse(BaseHTTPRequestHandler):
        def do_POST(self):
            self.rfile.read(int(self.headers["Content-Length"]))
            if self.path == "/tokenize":
                payload = {"tokens": [11]}
            else:
                Event().wait(5.2)
                payload = {"content": '{"op":"stop"}', "tokens_evaluated": 1,
                           "tokens_predicted": 4, "truncated": False}
            self.send_response(200)
            self.end_headers()
            self.wfile.write(json.dumps(payload).encode())

        def log_message(self, *args):
            pass

    with ThreadingHTTPServer(("127.0.0.1", 0), SlowResponse) as server:
        serving = Thread(target=server.serve_forever, kwargs={"poll_interval": 0.02})
        serving.start()
        try:
            _, send = gate["prepare_llama"](server.server_port, "Synthetic prompt.")
            assert send(monotonic() + 12, Event()) == ({"op": "stop"}, Usage(1, 4))
        finally:
            server.shutdown()
            serving.join()


def test_cost_record_keeps_known_input_output_and_subsets_separate():
    budget = Budget(2)
    budget.model(0, 200, reply)
    budget.model(0, 200, lambda *_: ("second", Usage(20, 5, cached=2, reasoning=1)))
    with pytest.raises(Refused, match="unknown_usage"):
        budget.model(0, 200, lambda *_: (None, None))
    assert budget.usage() == [Usage(120, 25, cached=82, reasoning=11), Usage(0, 0)]
    assert budget.snapshot()[0] == {"requests": 3, "tools": 0, "tokens": 145, "unknown": 1}


@pytest.mark.parametrize("held", [False, True])
def test_runner_handoff_delivers_whole_block_or_nothing_and_keeps_archives(tmp_path, held):
    base = "e" * 40
    tasks = [dict(task="desk", issue=7, title="Desk hours", paths=["notes/desk.txt"])]
    source = "receipts/nexus/desk.txt" if held else "notes/desk.txt"
    texts = {"solo": "Doors open at 09:00 (`notes/desk.txt:1`).",
             "independent": "Use the east entrance (`notes/desk.txt:2`).",
             "nexus": f"The desk opens at 10:00 (`{source}:1`)."}
    block = {}
    for arm, workers in (("solo", 1), ("independent", 2), ("nexus", 2)):
        ledger, credentials = None, ()
        if arm == "nexus":
            ledger = Pilot(tmp_path / "pilot.db")
            ledger.initialize("example/project", publication_limit=0, active_limit=2, lease_seconds=900)
            ledger.add_task(base=base, **tasks[0])
            credentials = [ledger.enroll(f"worker-{i}", f"owner-{i}", "contributor") for i in range(2)]

        def prepare(worker, history, text=texts[arm]):
            step = len(history) - 1
            action = ({"op": "stop"} if worker or step > 1 else
                      [{"op": "start", "task": "desk"}, {"op": "submit", "report": text}][step])
            return 200, lambda *_: (action, Usage(100, 20))

        block[arm] = gate["run_arm"](base, tasks, {"notes/desk.txt": "a\nb\n"}, workers, prepare,
                                     ledger=ledger, credentials=credentials)
    operator, inbox = tmp_path / "operator", tmp_path / "inbox"
    operator.mkdir(mode=0o700)
    inbox.mkdir(mode=0o700)
    evidence = {"notes/desk.txt": ["Doors open at 09:00.", "Use the east entrance."],
                source: ["The desk opens at 10:00."]}
    ids = gate["archive"](block, evidence, base, operator)
    arms = json.loads((operator / "arm-map.json").read_bytes())
    assert sorted(arms.values()) == ["independent", "nexus", "solo"] and sorted(arms) == sorted(ids)
    with pytest.raises(FileExistsError):
        gate["archive"](block, evidence, base, operator)
    archives = {path: path.read_bytes() for path in operator.iterdir()}
    hold = None
    if held:
        nexus_id = next(i for i, arm in arms.items() if arm == "nexus")
        hold = {"reason": "attribution_in_citation", "report_id": nexus_id, "source_path": source}

    delivered = gate["deliver"](operator, inbox, hold)

    for path, original in archives.items():
        assert path.read_bytes() == original, f"Handoff changed {path.name}"
    resources = json.loads(archives[operator / "resources.json"])
    assert [resources[arm]["counters"][0]["requests"] for arm in ("solo", "independent", "nexus")] == [3, 3, 3]
    if held:
        assert delivered == 0 and not list(inbox.iterdir()), "An irreducible cue must prevent every reviewer artifact"
        assert json.loads((operator / "deviation.json").read_bytes()) == {"status": "unscored"} | hold
        return
    assert delivered == 3 and [path.name for path in inbox.iterdir()] == ["evaluator.json"]
    packet = json.loads((inbox / "evaluator.json").read_bytes())
    assert sorted(packet) == ["evidence", "reports", "revision"]
    assert sorted(row["text"] for row in packet["reports"]) == sorted(texts.values())
    assert all(set(row) == {"report_id", "task_id", "text"} for row in packet["reports"])
    assert "nexus" not in json.dumps(packet) and not (operator / "deviation.json").exists()
    with pytest.raises(FileExistsError):
        gate["deliver"](operator, inbox)
