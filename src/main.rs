// power-meter: samples the power sensors every few seconds, stores the energy
// per minute in SQLite and serves a small dashboard plus /api/status.
mod config;
mod meter;
mod sensors;
mod store;

use std::error::Error;
use std::io::ErrorKind;
use std::path::Path;
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};
use tiny_http::{Header, Method, Request, Response, Server};

use config::Config;
use meter::Power;
use sensors::{Sample, Sources};
use store::Store;

const MAX_GAP_SAMPLES: f64 = 5.0; // longer gaps mean the computer slept: don't count them
const HISTORY_HOURS: i64 = 24;
const HISTORY_DAYS: i64 = 30;
const PORT_RETRY: Duration = Duration::from_secs(5);
const WH_PER_KWH: f64 = 1000.0;

// The dashboard is built into the binary, so it runs from any folder.
const STATIC_FILES: &[(&str, &str, &str)] = &[
    (
        "/",
        include_str!("../public/index.html"),
        "text/html; charset=utf-8",
    ),
    (
        "/app.js",
        include_str!("../public/app.js"),
        "text/javascript; charset=utf-8",
    ),
    (
        "/styles.css",
        include_str!("../public/styles.css"),
        "text/css; charset=utf-8",
    ),
];

/// Everything the sampler and the web server share.
struct Meter {
    store: Store,
    previous: Sample,
    latest: Option<Power>,
}

fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    let config = Config::load(|key| std::env::var(key).ok())?;
    let sources = sensors::discover_sources();
    if let Some(dir) = Path::new(&config.db_path)
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
    {
        std::fs::create_dir_all(dir)?;
    }
    let store = Store::open(&config.db_path)?;
    let server = listen(&config)?;

    let cpu_source = match (sources.rapl.is_empty(), sources.soc.is_empty()) {
        (false, _) => "rapl",
        (true, false) => "soc-sensor",
        (true, true) => "estimate",
    };
    println!("power-meter on http://{}:{}", config.host, config.port);
    println!(
        "CPU power: {cpu_source}, GPU sensors: {}",
        sources.gpu.len()
    );

    let previous = sensors::read_sample(&sources);
    let meter = Mutex::new(Meter {
        store,
        previous,
        latest: None,
    });
    thread::scope(|s| {
        s.spawn(|| sample_forever(&meter, &sources, &config));
        for request in server.incoming_requests() {
            respond(request, &meter, &config);
        }
    });
    Ok(())
}

/// Another instance (usually the background service) may already serve this
/// port: wait instead of crashing, so only one process ever counts energy.
fn listen(config: &Config) -> Result<Server, Box<dyn Error>> {
    let mut waiting = false;
    loop {
        match Server::http((config.host.as_str(), config.port)) {
            Ok(server) => return Ok(server),
            Err(e)
                if e.downcast_ref::<std::io::Error>()
                    .is_some_and(|e| e.kind() == ErrorKind::AddrInUse) =>
            {
                if !waiting {
                    println!("Port {} is in use, waiting for it to be free", config.port);
                    waiting = true;
                }
                thread::sleep(PORT_RETRY);
            }
            Err(e) => {
                return Err(
                    format!("Could not listen on {}:{}: {e}", config.host, config.port).into(),
                );
            }
        }
    }
}

fn sample_forever(meter: &Mutex<Meter>, sources: &Sources, config: &Config) {
    let interval = Duration::from_secs_f64(config.sample_ms / 1000.0);
    loop {
        thread::sleep(interval);
        let current = sensors::read_sample(sources);
        let mut m = meter.lock().unwrap_or_else(|e| e.into_inner());
        let dt_sec = (current.t_ms - m.previous.t_ms) / 1000.0;
        if dt_sec > 0.0 && dt_sec <= MAX_GAP_SAMPLES * config.sample_ms / 1000.0 {
            let power = meter::compute_power(&m.previous, &current, sources, config);
            let added = m.store.add(
                (current.t_ms / 1000.0) as i64,
                meter::watt_hours(power.cpu_w, dt_sec),
                meter::watt_hours(power.gpu_w, dt_sec),
                meter::watt_hours(power.other_w, dt_sec),
            );
            if let Err(e) = added {
                eprintln!("Could not save the sample: {e}");
            }
            m.latest = Some(power);
        }
        m.previous = current;
    }
}

fn status(meter: &Mutex<Meter>, config: &Config) -> rusqlite::Result<Value> {
    let m = meter.lock().unwrap_or_else(|e| e.into_inner());
    let price = config.price_per_kwh;
    let energy = |totals: store::Totals| {
        let kwh = totals.wh / WH_PER_KWH;
        json!({ "kwh": kwh, "cost": kwh * price, "since": totals.since })
    };
    let now = (sensors::now_ms() / 1000.0) as i64;
    let days: Vec<Value> = m
        .store
        .days(HISTORY_DAYS)?
        .into_iter()
        .map(|d| {
            let kwh = d.wh / WH_PER_KWH;
            json!({ "day": d.day, "wh": d.wh, "minutes": d.minutes, "kwh": kwh, "cost": kwh * price })
        })
        .collect();
    Ok(json!({
        "now": m.latest,
        "today": energy(m.store.totals_since(m.store.local_midnight()?)?),
        "total": energy(m.store.totals_since(0)?),
        "pricePerKwh": price,
        "currency": config.currency,
        "series": m.store.series_since(now - HISTORY_HOURS * 3600)?,
        "days": days,
    }))
}

fn respond(request: Request, meter: &Mutex<Meter>, config: &Config) {
    let path = request.url().split('?').next().unwrap_or("/").to_string();
    let reply = if *request.method() != Method::Get {
        Response::from_data(Vec::new()).with_status_code(405)
    } else if path == "/api/status" {
        match status(meter, config) {
            Ok(body) => Response::from_data(body.to_string().into_bytes())
                .with_header(header("Content-Type", "application/json"))
                .with_header(header("Cache-Control", "no-store")),
            Err(e) => {
                eprintln!("Status failed: {e}");
                Response::from_data(b"Internal error".to_vec()).with_status_code(500)
            }
        }
    } else if let Some((_, body, kind)) = STATIC_FILES.iter().find(|(p, _, _)| *p == path) {
        Response::from_data(body.as_bytes().to_vec()).with_header(header("Content-Type", kind))
    } else {
        Response::from_data(b"Not found".to_vec()).with_status_code(404)
    };
    // A dropped connection is not our problem; there is no one left to tell.
    let _ = request.respond(reply);
}

fn header(name: &str, value: &str) -> Header {
    Header::from_bytes(name.as_bytes(), value.as_bytes()).expect("valid header")
}
