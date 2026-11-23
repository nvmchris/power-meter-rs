// Runtime settings from environment variables (see .env.example).

#[derive(Debug)]
pub struct Config {
    pub port: u16,
    pub host: String,
    pub price_per_kwh: f64,
    pub currency: String,
    pub base_watts: f64,
    pub psu_efficiency: f64,
    pub cpu_idle_watts: f64,
    pub cpu_max_watts: f64,
    pub sample_ms: f64,
    pub db_path: String,
}

impl Config {
    /// Builds the config from `get` (an environment lookup), failing fast on bad values.
    pub fn load(get: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        let number = |key: &str, default: f64, min: f64, max: f64| {
            let raw = get(key).filter(|v| !v.is_empty());
            let value = raw
                .as_deref()
                .map_or(Ok(default), |v| v.trim().parse::<f64>());
            match value {
                Ok(v) if v.is_finite() && (min..=max).contains(&v) => Ok(v),
                _ => Err(format!(
                    "{key} must be a number between {min} and {max}, got \"{}\"",
                    raw.unwrap_or_default()
                )),
            }
        };
        let text = |key: &str, default: &str| {
            get(key)
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| default.into())
        };
        Ok(Self {
            port: number("PORT", 8104.0, 1.0, 65535.0)? as u16,
            host: text("HOST", "127.0.0.1"),
            price_per_kwh: number("PRICE_PER_KWH", 0.3, 0.0, f64::MAX)?,
            currency: text("CURRENCY", "€"),
            base_watts: number("BASE_WATTS", 45.0, 0.0, f64::MAX)?,
            psu_efficiency: number("PSU_EFFICIENCY", 0.9, 0.1, 1.0)?,
            cpu_idle_watts: number("CPU_IDLE_WATTS", 25.0, 0.0, f64::MAX)?,
            cpu_max_watts: number("CPU_MAX_WATTS", 90.0, 0.0, f64::MAX)?,
            sample_ms: number("SAMPLE_MS", 2000.0, 250.0, f64::MAX)?,
            db_path: text("DB_PATH", "data/power.db"),
        })
    }
}

#[cfg(test)]
pub fn test_config(pairs: &[(&str, &str)]) -> Result<Config, String> {
    Config::load(|key| {
        pairs
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| v.to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uses_defaults_and_overrides() {
        let config = test_config(&[("BASE_WATTS", "40"), ("CURRENCY", "")]).unwrap();
        assert_eq!(config.base_watts, 40.0);
        assert_eq!(config.port, 8104);
        assert_eq!(config.currency, "€");
    }

    #[test]
    fn rejects_invalid_values() {
        assert!(
            test_config(&[("PSU_EFFICIENCY", "2")])
                .unwrap_err()
                .contains("PSU_EFFICIENCY")
        );
        assert!(
            test_config(&[("PORT", "abc")])
                .unwrap_err()
                .contains("PORT")
        );
    }
}
