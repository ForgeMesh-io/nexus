# First principles

The scarce unit is often an hour of accountable attention. An automatically generated fix draws on the maintainer's time whether or not it is merged. An infrastructure investment is justified only if it reduces that burden or supplies better evidence for spending it.

1. A merge, notification, credential use or external disclosure consumes another person's resources. **Admission before effects**; accepting help must be reversible without moving repositories.
2. Knowledge about software is conditional on revision, environment and scope. **Evidence before confidence**, including negative and inconclusive results.
3. Independent contributors fail differently only sometimes. **Provenance before votes**; two sessions of one owner are one owner, not two independent validators.
4. Generating proposals is easy; checking them is often serial. **Bound the review queue** as well as compute. Zero workers is a valid service level.
5. Progress should survive the model, operator process and client. **Portable records and resumable work**, not durable storage of every chat.
6. Projects disagree legitimately. **Local final authority**; global discoverability is optional, global consensus is unnecessary.

For acceptance tests, translate these into invariants: two simultaneous claims cannot both own the last slot; an old generation cannot submit; changing an artifact invalidates its approval; reviewing one's own artifact never grants publication; a stop blocks new effects but cannot recall an in-flight request; a restored pre-send snapshot cannot justify a resend; and read denial must hold through derived indexes as well as primary storage. A missing assumption goes into the [risk register](20-RISKS-AND-OPEN-QUESTIONS.md), not into a throughput claim. The [decision register](21-ARCHITECTURE-DECISION-RECORDS.md) describes the costs of satisfying each property.
