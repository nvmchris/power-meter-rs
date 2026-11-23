// Reads the power sensors Linux exposes in /sys and the CPU times in /proc.
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const HWMON_DIR: &str = "/sys/class/hwmon";
const RAPL_DIR: &str = "/sys/class/powercap";
const MICRO: f64 = 1e6;

pub struct RaplDomain {
    pub energy: PathBuf,
    pub max_uj: f64,
}

/// The readable power sources, found once at startup.
/// - rapl: CPU package energy counters (usually root-only, see scripts/enable-rapl.sh)
/// - gpu:  discrete AMD GPUs report `power1_average`
/// - soc:  AMD integrated graphics report `power1_input`, which is the whole CPU package
pub struct Sources {
    pub rapl: Vec<RaplDomain>,
    pub gpu: Vec<PathBuf>,
    pub soc: Vec<PathBuf>,
}

#[derive(Clone, Copy)]
pub struct CpuTimes {
    pub idle: f64,
    pub total: f64,
}

/// One raw reading of every source.
pub struct Sample {
    pub t_ms: f64,
    pub rapl_uj: Vec<Option<f64>>,
    pub gpu_w: f64,
    pub soc_w: Option<f64>,
    pub cpu_times: Option<CpuTimes>,
}

fn read_number(path: &Path) -> Option<f64> {
    let value: f64 = fs::read_to_string(path).ok()?.trim().parse().ok()?;
    value.is_finite().then_some(value)
}

fn list_dir(dir: &str) -> Vec<String> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new(); // missing or not permitted
    };
    entries
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect()
}

/// Top-level CPU packages only, `intel-rapl:<n>` (also used on AMD).
fn is_rapl_package(name: &str) -> bool {
    name.strip_prefix("intel-rapl:")
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

pub fn discover_sources() -> Sources {
    let rapl = list_dir(RAPL_DIR)
        .into_iter()
        .filter(|name| is_rapl_package(name))
        .filter_map(|name| {
            let dir = Path::new(RAPL_DIR).join(name);
            let energy = dir.join("energy_uj");
            let max_uj = read_number(&dir.join("max_energy_range_uj"))?;
            read_number(&energy).map(|_| RaplDomain { energy, max_uj })
        })
        .collect();

    let (mut gpu, mut soc) = (Vec::new(), Vec::new());
    for name in list_dir(HWMON_DIR) {
        let dir = Path::new(HWMON_DIR).join(name);
        if fs::read_to_string(dir.join("name")).is_ok_and(|n| n.trim() == "amdgpu") {
            let (average, input) = (dir.join("power1_average"), dir.join("power1_input"));
            if read_number(&average).is_some() {
                gpu.push(average);
            } else if read_number(&input).is_some() {
                soc.push(input);
            }
        }
    }
    Sources { rapl, gpu, soc }
}

fn sum_watts(paths: &[PathBuf]) -> f64 {
    paths
        .iter()
        .map(|p| read_number(p).unwrap_or(0.0))
        .fold(0.0, |sum, w| sum + w) // an empty f64 sum() would be -0.0
        / MICRO
}

fn read_cpu_times() -> Option<CpuTimes> {
    let stat = fs::read_to_string("/proc/stat").ok()?;
    let fields: Vec<f64> = stat
        .lines()
        .next()?
        .split_whitespace()
        .skip(1)
        .filter_map(|f| f.parse().ok())
        .collect();
    if fields.len() < 5 {
        return None;
    }
    Some(CpuTimes {
        idle: fields[3] + fields[4], // idle + iowait
        total: fields.iter().take(8).sum(),
    })
}

pub fn now_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as f64
}

pub fn read_sample(sources: &Sources) -> Sample {
    Sample {
        t_ms: now_ms(),
        rapl_uj: sources
            .rapl
            .iter()
            .map(|d| read_number(&d.energy))
            .collect(),
        gpu_w: sum_watts(&sources.gpu),
        soc_w: (!sources.soc.is_empty()).then(|| sum_watts(&sources.soc)),
        cpu_times: read_cpu_times(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_top_level_rapl_packages_count() {
        assert!(is_rapl_package("intel-rapl:0"));
        assert!(!is_rapl_package("intel-rapl:0:1"));
        assert!(!is_rapl_package("intel-rapl:"));
        assert!(!is_rapl_package("intel-rapl-mmio:0"));
    }
}
