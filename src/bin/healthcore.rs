use omniview::healthcore::{
    db::Db,
    server::{self, DEFAULT_PORT},
    simulate::Simulator,
};
use serde_json::json;
use std::{path::PathBuf, sync::Arc};

const DEFAULT_SCHOOL_NODES: usize = 20;
const MAX_SCHOOL_NODES: usize = 200;

struct Options {
    port: u16,
    host: String,
    db: PathBuf,
    self_test: bool,
    simulate_school: Option<usize>,
    help: bool,
}

fn parse_args() -> Result<Options, String> {
    let args: Vec<String> = std::env::args().collect();
    parse_from(&args)
}

fn parse_from(args: &[String]) -> Result<Options, String> {
    let mut opts = Options {
        port: DEFAULT_PORT,
        host: "0.0.0.0".into(),
        db: omniview::healthcore::db_path(),
        self_test: false,
        simulate_school: None,
        help: false,
    };
    let mut i = 1;
    while i < args.len() {
        let arg = &args[i];
        if arg == "--help" || arg == "-h" {
            opts.help = true;
        } else if arg == "--self-test" {
            opts.self_test = true;
        } else if arg == "--simulate-school" {
            let next = args.get(i + 1).filter(|v| !v.starts_with('-'));
            opts.simulate_school = Some(match next {
                Some(value) => {
                    i += 1;
                    school_nodes(value)?
                }
                None => DEFAULT_SCHOOL_NODES,
            });
        } else if arg == "--port" || arg == "--host" || arg == "--db" {
            let value = args
                .get(i + 1)
                .ok_or_else(|| format!("missing value for {arg}"))?;
            apply_value(&mut opts, arg, value)?;
            i += 1;
        } else if let Some((key, value)) = arg.split_once('=') {
            match key {
                "--port" | "--host" | "--db" => apply_value(&mut opts, key, value)?,
                "--simulate-school" => opts.simulate_school = Some(school_nodes(value)?),
                _ => return Err(format!("unknown argument: {arg}")),
            }
        } else {
            return Err(format!("unknown argument: {arg}"));
        }
        i += 1;
    }
    Ok(opts)
}

fn school_nodes(value: &str) -> Result<usize, String> {
    let count = value
        .parse::<usize>()
        .map_err(|_| "invalid --simulate-school (expected 1..200)".to_string())?;
    if count == 0 || count > MAX_SCHOOL_NODES {
        return Err("invalid --simulate-school (expected 1..200)".into());
    }
    Ok(count)
}

fn apply_value(opts: &mut Options, key: &str, value: &str) -> Result<(), String> {
    match key {
        "--port" => {
            opts.port = value
                .parse::<std::num::NonZeroU16>()
                .map(std::num::NonZeroU16::get)
                .map_err(|_| "invalid --port (expected 1..65535)".to_string())?
        }
        "--host" => opts.host = value.to_string(),
        "--db" => opts.db = PathBuf::from(value),
        _ => return Err(format!("unknown argument: {key}")),
    }
    Ok(())
}

fn main() {
    let opts = match parse_args() {
        Ok(opts) => opts,
        Err(e) => {
            eprintln!("omniview-healthcore: {e}");
            std::process::exit(1);
        }
    };
    if opts.help {
        println!(
            "OmniView HealthCore\nUsage: omniview-healthcore [--port <1..65535>] [--host <addr>] [--db <path>] [--simulate-school [1..200]] [--self-test]"
        );
        return;
    }
    if opts.self_test {
        let result = server::self_test();
        let report = match &result {
            Ok(value) => value.clone(),
            Err(e) => json!({"ok": false, "error": e}),
        };
        println!("{report}");
        let _ = std::fs::create_dir_all(omniview::healthcore::data_dir());
        let _ = std::fs::write(
            omniview::healthcore::data_dir().join("self-test.json"),
            report.to_string(),
        );
        std::process::exit(if result.is_ok() { 0 } else { 1 });
    }
    let db = match Db::open(&opts.db) {
        Ok(db) => Arc::new(db),
        Err(e) => {
            eprintln!(
                "omniview-healthcore: failed to open {}: {e}",
                opts.db.display()
            );
            std::process::exit(1);
        }
    };
    if let Some(count) = opts.simulate_school {
        server::set_simulated(true);
        Simulator::spawn(Arc::clone(&db), count);
        println!("OmniView HealthCore: demo mode, simulating {count} school computers");
    }
    let server = match server::bind(&opts.host, opts.port) {
        Ok(server) => server,
        Err(e) => {
            eprintln!(
                "omniview-healthcore: failed to bind {}:{}: {e}",
                opts.host, opts.port
            );
            std::process::exit(1);
        }
    };
    println!(
        "OmniView HealthCore {} ({}): listening on {}:{} (db: {})",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::ARCH,
        opts.host,
        opts.port,
        opts.db.display()
    );
    server::serve_bound(&server, db);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(values: &[&str]) -> Vec<String> {
        std::iter::once("omniview-healthcore")
            .chain(values.iter().copied())
            .map(String::from)
            .collect()
    }

    #[test]
    fn parses_defaults_and_overrides() {
        let defaults = parse_from(&argv(&[])).unwrap();
        assert_eq!(defaults.port, DEFAULT_PORT);
        assert_eq!(defaults.host, "0.0.0.0");
        assert!(!defaults.self_test);

        let opts = parse_from(&argv(&[
            "--port",
            "18787",
            "--db=:memory:",
            "--host",
            "127.0.0.1",
            "--self-test",
        ]))
        .unwrap();
        assert_eq!(opts.port, 18787);
        assert_eq!(opts.db.as_os_str(), ":memory:");
        assert_eq!(opts.host, "127.0.0.1");
        assert!(opts.self_test);
    }

    #[test]
    fn rejects_invalid_arguments() {
        assert!(parse_from(&argv(&["--port", "not-a-port"])).is_err());
        assert!(parse_from(&argv(&["--port=0"])).is_err());
        assert!(parse_from(&argv(&["--port", "65536"])).is_err());
        assert_eq!(parse_from(&argv(&["--port=65535"])).unwrap().port, 65535);
        assert!(parse_from(&argv(&["--unknown"])).is_err());
        assert!(parse_from(&argv(&["--port"])).is_err());
    }

    #[test]
    fn parses_simulate_school() {
        assert_eq!(parse_from(&argv(&[])).unwrap().simulate_school, None);
        assert_eq!(
            parse_from(&argv(&["--simulate-school", "20"]))
                .unwrap()
                .simulate_school,
            Some(20)
        );
        assert_eq!(
            parse_from(&argv(&["--simulate-school=12"]))
                .unwrap()
                .simulate_school,
            Some(12)
        );
        assert_eq!(
            parse_from(&argv(&["--simulate-school", "--port", "8788"]))
                .unwrap()
                .simulate_school,
            Some(DEFAULT_SCHOOL_NODES)
        );
        assert!(parse_from(&argv(&["--simulate-school", "0"])).is_err());
        assert!(parse_from(&argv(&["--simulate-school", "201"])).is_err());
    }
}
