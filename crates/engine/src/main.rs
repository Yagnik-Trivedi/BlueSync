//! BlueSync CLI.
//!
//! `engine --source N <output>[+ms] ...`   e.g. `engine --source 3 2 4+35`
//! `--net MS` adds Theater-mode network receivers heard MS ms after capture.
//! While running, type `c` (toggle test clicks), `m N` (measure output N with the mic),
//! `d N MS` (set delay), `v N 0..1` (volume), `q` (quit).

use std::error::Error;
use std::io::BufRead;

use engine::{Config, OutputCfg, Session, platform};

fn main() {
    if let Err(e) = run() {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    platform::com_init()?;
    let _lock = engine::single_instance().ok_or("BlueSync is already running")?;
    if engine::restore_after_crash() {
        println!("restored your audio settings from a previous run");
    }
    let outputs = platform::list_outputs()?;
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (mut source, mut net, mut picks) = (None, None, Vec::new());
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--source" => source = it.next().and_then(|s| s.parse::<usize>().ok()),
            "--net" => net = it.next().and_then(|s| s.parse::<f64>().ok()),
            _ => picks.push(parse_pick(a).ok_or(format!("bad argument `{a}`"))?),
        }
    }
    if picks.is_empty() && net.is_none() {
        println!("Usage: engine [--source N] [--net MS] <output>[+ms] ...");
        for (i, o) in outputs.iter().enumerate() {
            println!("  {}: {}", i + 1, o.name);
        }
        return Ok(());
    }
    let get = |n: usize| {
        outputs
            .get(n.wrapping_sub(1))
            .ok_or(format!("no output {n}"))
    };
    let source_id = match source {
        Some(n) => get(n)?.id.clone(),
        None => platform::default_output_id()?,
    };
    let is_cable = outputs.iter().any(|o| o.id == source_id && o.is_cable());
    let mut cfg_outputs = Vec::new();
    for (n, delay_ms) in picks {
        let o = get(n)?;
        if o.id == source_id {
            return Err(format!("output {n} is the capture source; pick another").into());
        }
        cfg_outputs.push(OutputCfg {
            id: o.id.clone(),
            name: o.name.clone(),
            delay_ms,
            volume: 1.0,
        });
    }
    if cfg_outputs.len() > 1 && platform::wifi_on_2_4ghz() {
        println!(
            "warning: Wi-Fi is on 2.4 GHz (shared with Bluetooth): use 5 GHz or a USB dongle if audio cracks"
        );
    }
    if cfg_outputs.len() > 3 {
        println!("warning: more than 3 Bluetooth devices is untested on one radio");
    }
    let mut session = Session::start(Config {
        source_id,
        mute_source: !is_cable,
        outputs: cfg_outputs,
        network_delay_ms: net,
    })?;
    for url in session.urls() {
        println!("Phones: open {url}");
    }
    println!(
        "Playing. Commands: c | m N | d N MS | v N VOL | t TEXT (message to all) | s (status, messages) | q"
    );

    let mut clicks = false;
    for line in std::io::stdin().lock().lines() {
        let line = line?;
        let w: Vec<&str> = line.split_whitespace().collect();
        let idx = |i: usize| {
            w.get(i)
                .and_then(|s| s.parse::<usize>().ok())
                .map(|n| n.wrapping_sub(1))
        };
        let num = |i: usize| w.get(i).and_then(|s| s.parse::<f64>().ok());
        match (w.first().copied(), idx(1), num(2)) {
            (Some("q"), ..) => break,
            (Some("t"), ..) => {
                let n = session.send_note("Laptop", line.trim_start().trim_start_matches('t'));
                println!("sent to {n} receivers");
            }
            (Some("c"), ..) => {
                clicks = !clicks;
                session.set_clicks(clicks);
                println!("test clicks {}", if clicks { "on" } else { "off" });
            }
            (Some("m"), Some(i), _) => match session.measure_latency_ms(i) {
                Ok(ms) => println!("output {}: {ms:.1} ms (compare across devices)", i + 1),
                Err(e) => println!("measure failed: {e}"),
            },
            (Some("d"), Some(i), Some(ms)) => session.set_delay_ms(i, ms),
            (Some("v"), Some(i), Some(v)) => session.set_volume(i, v as f32),
            _ => {
                for (i, s) in session.status().iter().enumerate() {
                    println!(
                        "{}: {} {:?} latency={:.1}/{:.0}ms speed={:+}ppm underruns={}{}",
                        i + 1,
                        s.name,
                        s.state,
                        s.latency_ms,
                        s.target_ms,
                        s.speed_ppm,
                        s.underruns,
                        if s.hands_free {
                            " HANDS-FREE (low quality)"
                        } else {
                            ""
                        }
                    );
                }
                for (name, text) in session.take_notes() {
                    println!("message from {name}: {text}");
                }
                for r in session.receivers() {
                    println!("receiver: {} ({})", r.name, r.addr);
                }
                if let Some(e) = session.error() {
                    println!("{e}");
                }
            }
        }
    }
    session.stop();
    Ok(())
}

/// `4` → (4, 0 ms), `4+35` → (4, 35 ms).
fn parse_pick(arg: &str) -> Option<(usize, f64)> {
    match arg.split_once('+') {
        Some((n, ms)) => Some((
            n.parse().ok()?,
            ms.parse().ok().filter(|m: &f64| *m >= 0.0)?,
        )),
        None => Some((arg.parse().ok()?, 0.0)),
    }
}

#[cfg(test)]
mod tests {
    use super::parse_pick;

    #[test]
    fn parses_picks() {
        assert_eq!(parse_pick("4"), Some((4, 0.0)));
        assert_eq!(parse_pick("4+35"), Some((4, 35.0)));
        assert_eq!(parse_pick("4+-5"), None);
        assert_eq!(parse_pick("x"), None);
    }
}
