//! `--agent`: this pc as a QuitFind device, as a background service without a window
//! (systemd user unit `quitfind-agent.service`, installed by the window's QuitFind card).
//! Every 15 s it reads the commands sent to this pc. On a locate request it first asks here, with a
//! notification (Allow/Deny, two minutes), unless the owner turned that off; then it reports where
//! the pc is (plek.rs). Other commands (ring, lock, camera…) are phone-only and ignored.
use crate::fmd::{self, Agent};
use crate::{Store, plek, store_path};
use std::process::Command;
use std::time::Duration;

const UNIT: &str = "quitfind-agent.service";
const STALE_MS: u64 = 10 * 60 * 1000; // a request sent while this pc was off is not answered later

/// Dutch on a Dutch desktop, English elsewhere.
pub fn tr<'a>(nl: &'a str, en: &'a str) -> &'a str {
    if std::env::var("LANG").is_ok_and(|l| l.starts_with("nl")) { nl } else { en }
}

fn notify(text: &str) {
    let _ = Command::new("notify-send").args(["--app-name=QuitFind", "QuitFind", text]).status();
}

/// Allow/Deny as a desktop notification; no answer within two minutes counts as Deny.
fn ask() -> bool {
    let text = tr(
        "Iemand vraagt via QuitFind waar deze pc is. Delen? De wifi-netwerken in de buurt gaan dan naar beaconDB om de plek te bepalen.",
        "Someone asks via QuitFind where this pc is. Share it? The wifi networks nearby then go to beaconDB to find the spot.",
    );
    Command::new("timeout")
        .args(["130", "notify-send", "--app-name=QuitFind", "--icon=find-location", "--expire-time=120000"])
        .arg(format!("--action=allow={}", tr("Toestaan", "Allow")))
        .arg(format!("--action=deny={}", tr("Weigeren", "Deny")))
        .args(["QuitFind", text])
        .output()
        .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "allow")
}

fn load() -> Store {
    std::fs::read_to_string(store_path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

pub fn run() -> ! {
    let mut agent: Option<(String, Agent)> = None; // made for this pc account
    loop {
        let store = load(); // read again every round: the window may have changed the settings
        let pc = store.quitfind.as_ref().and_then(|q| q.pc.clone().filter(|p| p.on).map(|p| (q.server.clone(), p)));
        let wait = match pc {
            None => {
                agent = None;
                60 // not findable (now): look at the settings again in a minute
            }
            Some((server, pc)) => {
                if agent.as_ref().is_none_or(|(u, _)| *u != pc.user) {
                    agent = Agent::new(&server, &pc).ok().map(|a| (pc.user.clone(), a));
                }
                match agent.as_mut().map(|(_, a)| a.take_commands()) {
                    Some(Ok(cmds)) => {
                        let now = fmd::now_ms();
                        let locate = cmds.iter().any(|(ms, c)| c.starts_with("locate") && now.saturating_sub(*ms) < STALE_MS);
                        if locate {
                            let allowed = !pc.ask || ask();
                            eprintln!("locate request: {}", if allowed { "allowed" } else { "denied or not answered" });
                            if allowed {
                                answer(agent.as_mut().map(|(_, a)| a).expect("agent"), store.computer);
                            }
                        }
                        15
                    }
                    // a refused key: never hammer it (7 misses lock the account for 10 minutes)
                    Some(Err(e)) if matches!(e.status, 403 | 404 | 423) => {
                        eprintln!("the server refuses this pc's key ({}); trying again in an hour", e.text);
                        3600
                    }
                    Some(Err(e)) => {
                        eprintln!("reading commands failed: {}", e.text);
                        60
                    }
                    None => {
                        eprintln!("could not log in to the server; trying again in a minute");
                        60
                    }
                }
            }
        };
        std::thread::sleep(Duration::from_secs(wait));
    }
}

/// Wifi position first (also right when the pc was moved); otherwise the spot set on the map.
fn answer(agent: &mut Agent, fixed: Option<(f64, f64)>) {
    let sent = match (plek::via_wifi(), fixed) {
        (Ok(p), _) => agent.send_fix(p.lat, p.lon, p.accuracy, "wifi").map(|_| "wifi").map_err(|e| e.text),
        (Err(e), Some((lat, lon))) => {
            eprintln!("no wifi position ({e}); using the spot set on the map");
            agent.send_fix(lat, lon, 50.0, "fixed").map(|_| "fixed").map_err(|e| e.text)
        }
        (Err(e), None) => Err(e),
    };
    match sent {
        Ok(how) => eprintln!("location sent ({how})"),
        Err(e) => {
            eprintln!("location not sent: {e}");
            notify(&format!("{}: {e}", tr("De locatie van deze pc kon niet worden gedeeld", "Could not share the location of this pc")));
        }
    }
}

/// Install and start the user service (once; it idles while this pc is not findable).
pub fn install_service() -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    // after a rebuild the running binary reads as "<path> (deleted)"; the service needs the new file
    let exe = exe.to_string_lossy().trim_end_matches(" (deleted)").to_string();
    let dir = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config"))
        .join("systemd/user");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let unit = format!(
        "[Unit]\nDescription=QuitFind: this pc as a findable device (asks before sharing)\nAfter=network-online.target\n\n\
         [Service]\nExecStart=\"{}\" --agent\nRestart=on-failure\nRestartSec=30\n\n[Install]\nWantedBy=default.target\n",
        exe
    );
    std::fs::write(dir.join(UNIT), unit).map_err(|e| e.to_string())?;
    let ok = |args: &[&str]| Command::new("systemctl").arg("--user").args(args).status().is_ok_and(|s| s.success());
    if ok(&["daemon-reload"]) && ok(&["enable", "--now", UNIT]) { Ok(()) } else { Err("systemctl --user failed".into()) }
}
