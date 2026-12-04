use regex::Regex;
use serde_json::{Value, json};
use std::{collections::BTreeSet, env, fs, process::Command, sync::LazyLock};

fn has_tool(name: &str) -> bool {
    env::var_os("PATH")
        .iter()
        .flat_map(env::split_paths)
        .any(|dir| {
            let path = dir.join(format!("{name}{}", env::consts::EXE_SUFFIX));
            let Ok(metadata) = path.metadata() else {
                return false;
            };
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
            }
            #[cfg(not(unix))]
            metadata.is_file()
        })
}

fn probe(tool: &str, args: &[&str]) -> String {
    if !cfg!(target_os = "linux") || !has_tool(tool) || !has_tool("timeout") {
        return String::new();
    }
    Command::new("timeout")
        .args(["-k", "2", "20", tool])
        .args(args)
        .output()
        .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
        .unwrap_or_default()
}

fn windows_probe() -> String {
    if !cfg!(target_os = "windows") || !has_tool("powershell") {
        return String::new();
    }
    Command::new("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "$cs = Get-CimInstance Win32_ComputerSystem | Select-Object -Property TotalPhysicalMemory; $gpu = @(Get-CimInstance Win32_VideoController | Select-Object -Property Name,DriverVersion); @{TotalPhysicalMemory=$cs.TotalPhysicalMemory; Gpus=$gpu} | ConvertTo-Json -Compress",
        ])
        .output()
        .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
        .unwrap_or_default()
}

pub fn parse_windows_cim_json(raw: &str) -> (u64, Vec<(String, Option<String>)>) {
    let Ok(val) = serde_json::from_str::<Value>(raw.trim()) else {
        return (0, vec![]);
    };
    let mem_gb = val["TotalPhysicalMemory"]
        .as_u64()
        .map_or(0, |b| b / (1024 * 1024 * 1024));
    let mut gpus = vec![];
    match &val["Gpus"] {
        Value::Array(items) => {
            for item in items {
                if let Some(name) = item["Name"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    let driver = item["DriverVersion"]
                        .as_str()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned);
                    gpus.push((name.to_owned(), driver));
                }
            }
        }
        Value::Object(item) => {
            if let Some(name) = item
                .get("Name")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let driver = item
                    .get("DriverVersion")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned);
                gpus.push((name.to_owned(), driver));
            }
        }
        _ => {}
    }
    (mem_gb, gpus)
}

pub fn detect() -> Value {
    let arch = match env::consts::ARCH {
        "x86" => "i686",
        "aarch64" if cfg!(target_os = "macos") => "arm64",
        a => a,
    };
    let os = if cfg!(target_os = "macos") {
        "darwin"
    } else {
        env::consts::OS
    };
    let mut tags = BTreeSet::from([format!("os:{os}"), format!("arch:{arch}")]);
    for tool in [
        "git",
        "gh",
        "docker",
        "podman",
        "python3",
        "cmake",
        "ninja",
        "clang",
        "gcc",
        "cargo",
        "vulkaninfo",
    ] {
        if has_tool(tool) {
            tags.insert(format!("tool:{tool}"));
        }
    }
    let mut gpus = Vec::new();
    static VULKAN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?s)deviceName\s*=\s*([^\n]+)\n.*?driverID\s*=\s*(\S+)").unwrap()
    });
    static POLARIS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"ellesmere|polaris|rx ?(4[6-8]0|5[5-9]0)").unwrap());
    for captures in VULKAN.captures_iter(&probe("vulkaninfo", &["--summary"])) {
        let name = captures[1].trim();
        let driver = &captures[2];
        if name.to_ascii_lowercase().contains("llvmpipe")
            || driver.to_ascii_lowercase().contains("lavapipe")
        {
            continue;
        }
        tags.insert("gpu:vulkan".into());
        gpus.push((name.to_owned(), Some(driver.to_owned())));
    }
    let win_info = if cfg!(target_os = "windows") {
        parse_windows_cim_json(&windows_probe())
    } else {
        (0, vec![])
    };
    if gpus.is_empty() && !win_info.1.is_empty() {
        gpus.extend(win_info.1);
    }
    if gpus.is_empty() {
        for line in probe("lspci", &[]).lines().filter(|l| {
            ["VGA", "3D controller", "Display controller"]
                .iter()
                .any(|s| l.contains(s))
        }) {
            gpus.push((
                line.split_once(": ")
                    .map_or(line, |(_, name)| name)
                    .trim()
                    .into(),
                None,
            ));
        }
    }
    for (name, driver) in &gpus {
        let name = name.to_ascii_lowercase();
        let mut add = |tag: &str| {
            tags.insert(tag.to_owned());
        };
        if ["amd", "radeon", "ati"].iter().any(|s| name.contains(s)) {
            add("gpu:amd");
            if POLARIS.is_match(&name) {
                add("gpu:gfx803");
            }
        } else if name.contains("nvidia") || name.contains("geforce") {
            add("gpu:nvidia");
        } else if name.contains("intel") {
            add("gpu:intel");
        }
        if driver
            .as_ref()
            .is_some_and(|d| d.to_ascii_uppercase().ends_with("RADV"))
            || name.contains("radv")
        {
            add("driver:radv");
        }
    }
    let cpus = std::thread::available_parallelism().map_or(1, usize::from);
    for n in [4, 8, 16] {
        if cpus >= n {
            tags.insert(format!("cpu:{n}c"));
        }
    }
    let linux_ram = fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|s| {
            s.lines().find_map(|l| {
                l.strip_prefix("MemTotal:")?
                    .split_whitespace()
                    .next()?
                    .parse::<u64>()
                    .ok()
            })
        })
        .unwrap_or(0)
        / (1024 * 1024);
    let ram = if linux_ram > 0 { linux_ram } else { win_info.0 };
    for n in [8, 16, 32, 64] {
        if ram >= n {
            tags.insert(format!("ram:{n}g"));
        }
    }
    let gpus: Vec<_> = gpus
        .iter()
        .map(|(name, driver)| json!({"name": name, "driver": driver}))
        .collect();
    json!({"tags": tags, "gpus": gpus, "cpus": cpus, "ram_gb": ram})
}

#[cfg(test)]
mod tests {
    use super::parse_windows_cim_json;

    #[test]
    fn windows_cim_parser_extracts_ram_and_gpus_without_identifiers() {
        let sample = r#"{"TotalPhysicalMemory":34359738368,"Gpus":[{"Name":"NVIDIA GeForce RTX 4070","DriverVersion":"31.0.15.5186","PNPDeviceID":"SECRET"}]}"#;
        let (ram, gpus) = parse_windows_cim_json(sample);
        assert_eq!(ram, 32);
        assert_eq!(gpus.len(), 1);
        assert_eq!(gpus[0].0, "NVIDIA GeForce RTX 4070");

        let single = r#"{"TotalPhysicalMemory":17179869184,"Gpus":{"Name":"AMD Radeon RX 580","DriverVersion":"31.0.21912.14"}}"#;
        let (ram2, gpus2) = parse_windows_cim_json(single);
        assert_eq!(ram2, 16);
        assert_eq!(gpus2[0].0, "AMD Radeon RX 580");
    }
}
