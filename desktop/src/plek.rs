//! Where is this pc? Only after consent (see agent.rs): the wifi networks nearby, as NetworkManager
//! sees them, go to beaconDB (an open location service without accounts), which answers with a
//! position. A pc has no GPS; without wifi the spot set on the map ("This computer") is used.
use serde_json::{Value, json};
use std::time::Duration;

pub struct Plek {
    pub lat: f64,
    pub lon: f64,
    pub accuracy: f64,
}

const BEACONDB: &str = "https://api.beacondb.net/v1/geolocate";

/// `nmcli -t -f SIGNAL,BSSID,SSID device wifi list` → (BSSID, dBm). Terse mode escapes ':' and '\'
/// inside a field with '\'. Networks whose name ends in "_nomap" opted out of location services.
fn parse_nmcli(out: &str) -> Vec<(String, i32)> {
    out.lines()
        .filter_map(|line| {
            let (mut fields, mut cur, mut esc) = (Vec::new(), String::new(), false);
            for ch in line.chars() {
                if esc {
                    cur.push(ch);
                    esc = false;
                } else if ch == '\\' {
                    esc = true;
                } else if ch == ':' {
                    fields.push(std::mem::take(&mut cur));
                } else {
                    cur.push(ch);
                }
            }
            fields.push(cur);
            let [signal, bssid, ssid]: [String; 3] = fields.try_into().ok()?;
            let signal: i32 = signal.parse().ok()?;
            let bssid = bssid.to_uppercase();
            let mac = bssid.len() == 17 && bssid.split(':').all(|p| p.len() == 2 && p.chars().all(|c| c.is_ascii_hexdigit()));
            (mac && !ssid.ends_with("_nomap")).then(|| (bssid, signal / 2 - 100)) // nmcli gives 0..100 %
        })
        .collect()
}

pub fn via_wifi() -> Result<Plek, String> {
    let out = std::process::Command::new("nmcli")
        .args(["-t", "-f", "SIGNAL,BSSID,SSID", "device", "wifi", "list", "--rescan", "auto"])
        .output()
        .map_err(|e| format!("nmcli: {e}"))?;
    let aps = parse_nmcli(&String::from_utf8_lossy(&out.stdout));
    if aps.len() < 2 {
        return Err("fewer than two wifi networks nearby".into());
    }
    let body = json!({
        "considerIp": false,
        "wifiAccessPoints": aps.iter().map(|(m, s)| json!({"macAddress": m, "signalStrength": s})).collect::<Vec<_>>(),
    });
    let http = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(20))
        .user_agent("QuitFind-desktop")
        .build()
        .map_err(|e| e.to_string())?;
    let r = http.post(BEACONDB).json(&body).send().map_err(|e| format!("beaconDB: {e}"))?;
    if !r.status().is_success() {
        return Err(format!("beaconDB: HTTP {}", r.status().as_u16()));
    }
    let v: Value = r.json().map_err(|e| format!("beaconDB: {e}"))?;
    let (lat, lon) = (v["location"]["lat"].as_f64().unwrap_or(f64::NAN), v["location"]["lng"].as_f64().unwrap_or(f64::NAN));
    if !(lat.abs() <= 90.0 && lon.abs() <= 180.0) {
        return Err("beaconDB gave no usable position".into());
    }
    Ok(Plek { lat, lon, accuracy: v["accuracy"].as_f64().unwrap_or(100.0).clamp(1.0, 100_000.0) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nmcli_lines() {
        let out = "80:AA\\:BB\\:CC\\:DD\\:EE\\:01:Thuis\n\
                   40:aa\\:bb\\:cc\\:dd\\:ee\\:02:Buren\\:5G\n\
                   60:AA\\:BB\\:CC\\:DD\\:EE\\:03:Kroeg_nomap\n\
                   50:AA\\:BB\\:CC\\:DD\\:EE\\:04:\n\
                   xx:AA\\:BB\\:CC\\:DD\\:EE\\:05:Kapot\n";
        assert_eq!(
            parse_nmcli(out),
            vec![("AA:BB:CC:DD:EE:01".into(), -60), ("AA:BB:CC:DD:EE:02".into(), -80), ("AA:BB:CC:DD:EE:04".into(), -75)]
        );
    }
}
