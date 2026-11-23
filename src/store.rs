// Energy log in SQLite: one row per minute, in watt-hours. Same schema as the
// Node.js version, so an existing data/power.db keeps its history.
use rusqlite::{Connection, Result, params};
use serde::Serialize;

const SECONDS_PER_MINUTE: i64 = 60;

pub struct Store {
    db: Connection,
}

pub struct Totals {
    pub wh: f64,
    pub since: Option<i64>,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct Point {
    pub ts: i64,
    pub watts: f64,
}

#[derive(Serialize)]
pub struct Day {
    pub day: String,
    pub wh: f64,
    pub minutes: i64,
}

impl Store {
    pub fn open(path: &str) -> Result<Self> {
        let db = Connection::open(path)?;
        db.execute_batch(
            "PRAGMA journal_mode = WAL;
             CREATE TABLE IF NOT EXISTS minutes (
               ts INTEGER PRIMARY KEY, -- unix seconds, start of the minute
               cpu_wh REAL NOT NULL,
               gpu_wh REAL NOT NULL,
               other_wh REAL NOT NULL
             );",
        )?;
        Ok(Self { db })
    }

    /// Adds energy to the minute that contains `ts` (unix seconds).
    pub fn add(&self, ts: i64, cpu_wh: f64, gpu_wh: f64, other_wh: f64) -> Result<()> {
        let minute = ts - ts % SECONDS_PER_MINUTE;
        self.db
            .prepare_cached(
                "INSERT INTO minutes (ts, cpu_wh, gpu_wh, other_wh) VALUES (?, ?, ?, ?)
                 ON CONFLICT (ts) DO UPDATE SET
                   cpu_wh = cpu_wh + excluded.cpu_wh,
                   gpu_wh = gpu_wh + excluded.gpu_wh,
                   other_wh = other_wh + excluded.other_wh",
            )?
            .execute(params![minute, cpu_wh, gpu_wh, other_wh])?;
        Ok(())
    }

    pub fn totals_since(&self, ts: i64) -> Result<Totals> {
        self.db.query_row(
            "SELECT COALESCE(SUM(cpu_wh + gpu_wh + other_wh), 0), MIN(ts) FROM minutes WHERE ts >= ?",
            [ts],
            |row| Ok(Totals { wh: row.get(0)?, since: row.get(1)? }),
        )
    }

    /// Average watts per minute since `ts`.
    pub fn series_since(&self, ts: i64) -> Result<Vec<Point>> {
        let mut stmt = self.db.prepare_cached(
            "SELECT ts, (cpu_wh + gpu_wh + other_wh) * 60 FROM minutes WHERE ts >= ? ORDER BY ts",
        )?;
        stmt.query_map([ts], |row| {
            Ok(Point {
                ts: row.get(0)?,
                watts: row.get(1)?,
            })
        })?
        .collect()
    }

    /// Totals of the most recent `limit` days (local time), newest first.
    pub fn days(&self, limit: i64) -> Result<Vec<Day>> {
        let mut stmt = self.db.prepare_cached(
            "SELECT date(ts, 'unixepoch', 'localtime') AS day,
                    SUM(cpu_wh + gpu_wh + other_wh), COUNT(*)
             FROM minutes GROUP BY day ORDER BY day DESC LIMIT ?",
        )?;
        stmt.query_map([limit], |row| {
            Ok(Day {
                day: row.get(0)?,
                wh: row.get(1)?,
                minutes: row.get(2)?,
            })
        })?
        .collect()
    }

    /// Unix seconds of today's local midnight.
    pub fn local_midnight(&self) -> Result<i64> {
        self.db.query_row(
            "SELECT CAST(strftime('%s', 'now', 'localtime', 'start of day', 'utc') AS INTEGER)",
            [],
            |row| row.get(0),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accumulates_energy_per_minute_and_sums_it() {
        let store = Store::open(":memory:").unwrap();
        store.add(600, 1.0, 2.0, 3.0).unwrap();
        store.add(605, 1.0, 0.0, 0.0).unwrap();
        store.add(660, 1.0, 1.0, 1.0).unwrap();

        assert_eq!(store.totals_since(0).unwrap().wh, 10.0);
        assert_eq!(store.totals_since(0).unwrap().since, Some(600));
        assert_eq!(store.totals_since(660).unwrap().wh, 3.0);
        assert_eq!(store.totals_since(9999).unwrap().since, None);
        assert_eq!(
            store.series_since(0).unwrap(),
            [
                Point {
                    ts: 600,
                    watts: 420.0
                },
                Point {
                    ts: 660,
                    watts: 180.0
                }
            ]
        );
        assert_eq!(store.days(5).unwrap()[0].minutes, 2);
    }

    #[test]
    fn local_midnight_is_within_the_last_day() {
        let store = Store::open(":memory:").unwrap();
        let midnight = store.local_midnight().unwrap();
        let now = crate::sensors::now_ms() as i64 / 1000;
        assert!(midnight <= now && now - midnight < 86_400);
    }
}
