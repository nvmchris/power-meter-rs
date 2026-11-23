// Turns two raw samples into watts.
use serde::Serialize;

use crate::config::Config;
use crate::sensors::{CpuTimes, Sample, Sources};

const MICRO: f64 = 1e6;
const SECONDS_PER_HOUR: f64 = 3600.0;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Power {
    pub cpu_w: f64,
    pub gpu_w: f64,
    pub other_w: f64,
    pub total_w: f64,
    pub cpu_source: &'static str,
}

/// Average watts between two readings of a RAPL energy counter that wraps at `max_uj`.
pub fn rapl_watts(prev_uj: f64, cur_uj: f64, max_uj: f64, dt_sec: f64) -> f64 {
    let delta_uj = if cur_uj >= prev_uj {
        cur_uj - prev_uj
    } else {
        cur_uj + max_uj - prev_uj
    };
    delta_uj / MICRO / dt_sec
}

/// CPU load (0-1) between two /proc/stat readings.
pub fn cpu_load(prev: CpuTimes, cur: CpuTimes) -> f64 {
    let total = cur.total - prev.total;
    if total <= 0.0 {
        return 0.0;
    }
    (1.0 - (cur.idle - prev.idle) / total).clamp(0.0, 1.0)
}

fn cpu_power(
    prev: &Sample,
    cur: &Sample,
    dt_sec: f64,
    sources: &Sources,
    config: &Config,
) -> (f64, &'static str) {
    let readings: Option<Vec<(f64, f64)>> = prev
        .rapl_uj
        .iter()
        .zip(&cur.rapl_uj)
        .map(|(p, c)| Some(((*p)?, (*c)?)))
        .collect();
    if let Some(readings) = readings.filter(|_| !sources.rapl.is_empty()) {
        let watts = readings
            .iter()
            .zip(&sources.rapl)
            .map(|((p, c), domain)| rapl_watts(*p, *c, domain.max_uj, dt_sec))
            .sum();
        return (watts, "rapl");
    }
    if let Some(watts) = cur.soc_w {
        return (watts, "soc-sensor");
    }
    let load = match (prev.cpu_times, cur.cpu_times) {
        (Some(p), Some(c)) => cpu_load(p, c),
        _ => 0.0,
    };
    (
        config.cpu_idle_watts + load * (config.cpu_max_watts - config.cpu_idle_watts),
        "estimate",
    )
}

/// Power draw between two samples. `other_w` is everything without a sensor:
/// the configured base load plus what the power supply loses as heat.
pub fn compute_power(prev: &Sample, cur: &Sample, sources: &Sources, config: &Config) -> Power {
    let dt_sec = (cur.t_ms - prev.t_ms) / 1000.0;
    let (cpu_w, cpu_source) = cpu_power(prev, cur, dt_sec, sources, config);
    let gpu_w = cur.gpu_w;
    let total_w = (cpu_w + gpu_w + config.base_watts) / config.psu_efficiency;
    Power {
        cpu_w,
        gpu_w,
        other_w: total_w - cpu_w - gpu_w,
        total_w,
        cpu_source,
    }
}

pub fn watt_hours(watts: f64, dt_sec: f64) -> f64 {
    watts * dt_sec / SECONDS_PER_HOUR
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::test_config;
    use crate::sensors::RaplDomain;

    fn config() -> Config {
        test_config(&[("BASE_WATTS", "40"), ("PSU_EFFICIENCY", "0.8")]).unwrap()
    }

    fn no_sensors() -> Sources {
        Sources {
            rapl: vec![],
            gpu: vec![],
            soc: vec![],
        }
    }

    fn sample(t_ms: f64) -> Sample {
        Sample {
            t_ms,
            rapl_uj: vec![],
            gpu_w: 0.0,
            soc_w: None,
            cpu_times: None,
        }
    }

    #[test]
    fn rapl_watts_converts_microjoules_and_handles_counter_wrap() {
        assert_eq!(rapl_watts(0.0, 100e6, 1e12, 2.0), 50.0);
        assert_eq!(rapl_watts(990e6, 10e6, 1000e6, 1.0), 20.0);
    }

    #[test]
    fn cpu_load_is_the_busy_share_of_elapsed_cpu_time() {
        let t = |idle, total| CpuTimes { idle, total };
        assert_eq!(cpu_load(t(100.0, 200.0), t(150.0, 400.0)), 0.75);
        assert_eq!(cpu_load(t(1.0, 1.0), t(1.0, 1.0)), 0.0);
    }

    #[test]
    fn prefers_rapl_then_the_soc_sensor_then_a_load_estimate() {
        let config = config();
        let rapl = Sources {
            rapl: vec![RaplDomain {
                energy: Default::default(),
                max_uj: 1e12,
            }],
            ..no_sensors()
        };
        let prev = Sample {
            rapl_uj: vec![Some(0.0)],
            soc_w: Some(99.0),
            ..sample(0.0)
        };
        let cur = Sample {
            rapl_uj: vec![Some(60e6)],
            soc_w: Some(99.0),
            ..sample(1000.0)
        };
        let via_rapl = compute_power(&prev, &cur, &rapl, &config);
        assert_eq!((via_rapl.cpu_source, via_rapl.cpu_w), ("rapl", 60.0));

        let cur = Sample {
            soc_w: Some(30.0),
            ..sample(1000.0)
        };
        let via_soc = compute_power(&sample(0.0), &cur, &no_sensors(), &config);
        assert_eq!((via_soc.cpu_source, via_soc.cpu_w), ("soc-sensor", 30.0));

        let idle = Sample {
            cpu_times: Some(CpuTimes {
                idle: 0.0,
                total: 0.0,
            }),
            ..sample(0.0)
        };
        let busy = Sample {
            cpu_times: Some(CpuTimes {
                idle: 0.0,
                total: 100.0,
            }),
            ..sample(1000.0)
        };
        let estimated = compute_power(&idle, &busy, &no_sensors(), &config);
        assert_eq!(
            (estimated.cpu_source, estimated.cpu_w),
            ("estimate", config.cpu_max_watts)
        );
    }

    #[test]
    fn adds_base_load_and_power_supply_loss_to_the_total() {
        let cur = Sample {
            soc_w: Some(30.0),
            gpu_w: 10.0,
            ..sample(1000.0)
        };
        let power = compute_power(&sample(0.0), &cur, &no_sensors(), &config());
        assert_eq!(power.total_w, 100.0); // (30 + 10 + 40) / 0.8
        assert_eq!(power.other_w, 60.0);
    }

    #[test]
    fn watt_hours_integrates_power_over_time() {
        assert_eq!(watt_hours(120.0, 1800.0), 60.0);
    }
}
