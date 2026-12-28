use axum::http::HeaderMap;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{collections::BTreeMap, fs, path::Path};

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub model: Option<String>,
    pub firmware: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub battery_voltage: Option<f64>,
    pub battery_percent: Option<f64>,
    pub rssi: Option<i32>,
    pub last_seen: String,
}

pub type Devices = BTreeMap<String, Device>;

pub fn load(dir: &Path) -> Result<Devices, String> {
    let path = dir.join("devices.json");
    if !path.exists() {
        return Ok(Devices::new());
    }
    serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}
pub fn save(dir: &Path, devices: &Devices) -> Result<(), String> {
    let tmp = dir.join("devices.json.tmp");
    fs::write(
        &tmp,
        serde_json::to_vec_pretty(devices).map_err(|e| e.to_string())?,
    )
    .and_then(|_| fs::rename(tmp, dir.join("devices.json")))
    .map_err(|e| e.to_string())
}
fn value<'a>(h: &'a HeaderMap, key: &str) -> Option<&'a str> {
    h.get(key)?
        .to_str()
        .ok()
        .filter(|v| !v.is_empty() && v.len() <= 64 && !v.chars().any(char::is_control))
}
pub fn observe(devices: &mut Devices, headers: &HeaderMap) -> Option<Device> {
    let id = value(headers, "id")?;
    let parts: Vec<_> = id.split(':').collect();
    if parts.len() != 6
        || !parts
            .iter()
            .all(|p| p.len() == 2 && p.chars().all(|c| c.is_ascii_hexdigit()))
    {
        return None;
    }
    let id = parts.join(":").to_ascii_uppercase();
    let d = devices.entry(id.clone()).or_insert_with(|| Device {
        name: format!(
            "TRMNL {}",
            id.replace(':', "").chars().skip(8).collect::<String>()
        ),
        id,
        ..Default::default()
    });
    if let Some(v) = value(headers, "model") {
        d.model = Some(v.to_owned());
    }
    if let Some(v) = value(headers, "fw-version") {
        d.firmware = Some(v.to_owned());
    }
    if let Some(v) = value(headers, "width")
        .and_then(|v| v.parse::<u32>().ok())
        .filter(|v| (1..=10000).contains(v))
    {
        d.width = Some(v);
    }
    if let Some(v) = value(headers, "height")
        .and_then(|v| v.parse::<u32>().ok())
        .filter(|v| (1..=10000).contains(v))
    {
        d.height = Some(v);
    }
    if let Some(v) = value(headers, "battery-voltage")
        .and_then(|v| v.parse::<f64>().ok())
        .filter(|v| (0.0..=10.0).contains(v))
    {
        d.battery_voltage = Some(v);
    }
    if let Some(v) = value(headers, "percent-charged")
        .and_then(|v| v.parse::<f64>().ok())
        .filter(|v| (0.0..=100.0).contains(v))
    {
        d.battery_percent = Some(v);
    } else if value(headers, "battery-voltage").is_some() {
        d.battery_percent = None;
    }
    if let Some(v) = value(headers, "rssi")
        .and_then(|v| v.parse::<i32>().ok())
        .filter(|v| (-150..=0).contains(v))
    {
        d.rssi = Some(v);
    }
    d.last_seen = Utc::now().to_rfc3339();
    Some(d.clone())
}

pub fn publish(ha: &crate::ha::HomeAssistant, d: &Device) -> Result<(), String> {
    let key = d.id.replace(':', "").to_ascii_lowercase();
    let mut device = json!({"identifiers":[format!("trmnl_studio_{key}")],"name":d.name,"manufacturer":"TRMNL","connections":[["mac",d.id]]});
    if let Some(v) = &d.model {
        device["model"] = json!(v);
    }
    if let Some(v) = &d.firmware {
        device["sw_version"] = json!(v);
    }
    let size = d.width.zip(d.height).map(|(w, h)| format!("{w} × {h} px"));
    // A rough linear estimate for voltage-only devices; the actual discharge curve varies.
    let estimated =
        d.battery_percent.is_none() && d.battery_voltage.is_some_and(|v| (2.5..=4.5).contains(&v));
    let battery = d.battery_percent.or_else(|| {
        d.battery_voltage
            .filter(|v| (2.5..=4.5).contains(v))
            .map(|v| (((v - 3.0) / 1.2 * 100.0).clamp(0.0, 100.0) * 10.0).round() / 10.0)
    });
    let values = [
        (
            "battery",
            "Batterie",
            battery.map(|v| json!(v)),
            Some("battery"),
            Some("%"),
        ),
        (
            "voltage",
            "Tension batterie",
            d.battery_voltage.map(|v| json!(v)),
            Some("voltage"),
            Some("V"),
        ),
        (
            "signal",
            "Signal Wi-Fi",
            d.rssi.map(|v| json!(v)),
            Some("signal_strength"),
            Some("dBm"),
        ),
        (
            "last_seen",
            "Dernier contact",
            Some(json!(d.last_seen)),
            Some("timestamp"),
            None,
        ),
        (
            "screen_size",
            "Définition écran",
            size.map(|v| json!(v)),
            None,
            None,
        ),
    ];
    for (suffix, name, value, class, unit) in values {
        let Some(value) = value else { continue };
        let topic = format!("trmnl_studio/{key}/{suffix}/state");
        let mut config = json!({"name":name,"unique_id":format!("trmnl_studio_{key}_{suffix}"),"state_topic":topic,"device":device,"origin":{"name":"TRMNL Studio"}});
        if let Some(v) = class {
            config["device_class"] = json!(v);
        }
        if let Some(v) = unit {
            config["unit_of_measurement"] = json!(v);
        }
        if matches!(suffix, "battery" | "voltage" | "signal") {
            config["state_class"] = json!("measurement");
        }
        if suffix == "battery" {
            let attributes = format!("trmnl_studio/{key}/battery/attributes");
            config["json_attributes_topic"] = json!(attributes);
            ha.mqtt_publish(
                &attributes,
                &json!({"source": if estimated { "estimated_from_voltage" } else { "device" }})
                    .to_string(),
            )?;
        }
        ha.mqtt_publish(
            &format!("homeassistant/sensor/trmnl_studio_{key}/{suffix}/config"),
            &config.to_string(),
        )?;
        let payload = value
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| value.to_string());
        ha.mqtt_publish(&topic, &payload)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn devices_are_distinct_and_invalid_measurements_are_ignored() {
        let mut devices = Devices::new();
        let mut h = HeaderMap::new();
        h.insert("id", "aa:bb:cc:dd:ee:01".parse().unwrap());
        h.insert("battery-voltage", "3.8".parse().unwrap());
        h.insert("percent-charged", "NaN".parse().unwrap());
        let d = observe(&mut devices, &h).unwrap();
        assert_eq!(d.name, "TRMNL EE01");
        assert_eq!(d.battery_voltage, Some(3.8));
        assert_eq!(d.battery_percent, None);
        h.insert("id", "aa:bb:cc:dd:ee:02".parse().unwrap());
        observe(&mut devices, &h).unwrap();
        assert_eq!(devices.len(), 2);
        h.insert("id", "bad".parse().unwrap());
        assert!(observe(&mut devices, &h).is_none());
    }
}
