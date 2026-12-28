use chrono::{DateTime, Duration, NaiveDate, TimeZone, Utc};
use chrono_tz::Tz;
use reqwest::blocking::Client;
use serde_json::{json, Value};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration as StdDuration,
};
use tungstenite::{connect, Message};

pub type Result<T> = std::result::Result<T, String>;
#[derive(Clone)]
pub struct HomeAssistant {
    pub base: String,
    pub ws: String,
    pub token: String,
}
impl HomeAssistant {
    pub fn new() -> Result<Self> {
        Ok(Self {
            base: std::env::var("HA_URL").unwrap_or("http://supervisor/core/api".into()),
            ws: std::env::var("HA_WS_URL").unwrap_or("ws://supervisor/core/websocket".into()),
            token: std::env::var("SUPERVISOR_TOKEN")
                .or_else(|_| std::env::var("HA_TOKEN"))
                .unwrap_or_default(),
        })
    }
    fn request(&self, method: reqwest::Method, path: &str, body: Option<Value>) -> Result<Value> {
        let mut r = client()?
            .request(
                method,
                format!("{}{}", self.base.trim_end_matches('/'), path),
            )
            .bearer_auth(&self.token);
        if let Some(b) = body {
            r = r.json(&b);
        }
        r.send()
            .and_then(|r| r.error_for_status())
            .and_then(|r| r.json())
            .map_err(|e| format!("Home Assistant : {e}"))
    }
    pub fn mqtt_publish(&self, topic: &str, payload: &str) -> Result<()> {
        self.request(
            reqwest::Method::POST,
            "/services/mqtt/publish",
            Some(json!({"topic": topic, "payload": payload, "retain": true, "qos": 1})),
        )
        .map(|_| ())
    }
    pub fn state(&self, entity: &str) -> Result<Value> {
        if !entity.starts_with("weather.") {
            return Err("Entité météo invalide".into());
        }
        self.entity_state(entity)
    }
    pub fn entity_state(&self, entity: &str) -> Result<Value> {
        if !entity.contains('.')
            || !entity
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '_')
        {
            return Err("Identifiant d'entité invalide".into());
        }
        self.request(reqwest::Method::GET, &format!("/states/{entity}"), None)
    }
    pub fn forecast(&self, entity: &str) -> Result<Value> {
        let v = self.request(
            reqwest::Method::POST,
            "/services/weather/get_forecasts?return_response=true",
            Some(json!({"entity_id":entity,"type":"daily"})),
        )?;
        v.pointer(&format!("/service_response/{entity}/forecast"))
            .cloned()
            .filter(Value::is_array)
            .ok_or("Prévisions indisponibles".into())
    }
    pub fn calendar(
        &self,
        entity: &str,
        start: NaiveDate,
        end: NaiveDate,
        tz: Tz,
    ) -> Result<Value> {
        if !entity.starts_with("calendar.")
            || !entity
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_')
        {
            return Err("Entité calendrier invalide".into());
        }
        let a = midnight(tz, start)?;
        let b = midnight(tz, end)?;
        let response = client()?
            .get(format!(
                "{}/calendars/{entity}",
                self.base.trim_end_matches('/')
            ))
            .bearer_auth(&self.token)
            .query(&[("start", a.to_rfc3339()), ("end", b.to_rfc3339())])
            .send()
            .and_then(|r| r.error_for_status())
            .and_then(|r| r.json::<Value>())
            .map_err(|e| e.to_string())?;
        if !response.is_array() {
            return Err("Réponse calendrier invalide".into());
        }
        Ok(response)
    }
    pub fn energy(&self, date: NaiveDate, tz: Tz) -> Result<Vec<BTreeMap<String, Option<f64>>>> {
        let start = midnight(tz, date)?.with_timezone(&Utc);
        let end = midnight(tz, date.succ_opt().ok_or("Date invalide")?)?.with_timezone(&Utc);
        let (mut socket, _) = connect(self.ws.as_str()).map_err(|e| e.to_string())?;
        match socket.get_mut() {
            tungstenite::stream::MaybeTlsStream::Plain(stream) => {
                stream
                    .set_read_timeout(Some(StdDuration::from_secs(25)))
                    .map_err(|e| e.to_string())?;
                stream
                    .set_write_timeout(Some(StdDuration::from_secs(25)))
                    .map_err(|e| e.to_string())?;
            }
            tungstenite::stream::MaybeTlsStream::Rustls(stream) => {
                stream
                    .sock
                    .set_read_timeout(Some(StdDuration::from_secs(25)))
                    .map_err(|e| e.to_string())?;
                stream
                    .sock
                    .set_write_timeout(Some(StdDuration::from_secs(25)))
                    .map_err(|e| e.to_string())?;
            }
            _ => {}
        }
        let recv = |s: &mut tungstenite::WebSocket<_>| -> Result<Value> {
            loop {
                let m = s.read().map_err(|e| e.to_string())?;
                if m.is_text() {
                    return serde_json::from_str(m.to_text().map_err(|e| e.to_string())?)
                        .map_err(|e| e.to_string());
                }
            }
        };
        if recv(&mut socket)?["type"] != "auth_required" {
            return Err("Authentification Home Assistant inattendue".into());
        }
        socket
            .send(Message::Text(
                json!({"type":"auth","access_token":self.token})
                    .to_string()
                    .into(),
            ))
            .map_err(|e| e.to_string())?;
        if recv(&mut socket)?["type"] != "auth_ok" {
            return Err("Authentification Home Assistant refusée".into());
        }
        let call =
            |s: &mut tungstenite::WebSocket<_>, id: u64, mut command: Value| -> Result<Value> {
                command["id"] = json!(id);
                s.send(Message::Text(command.to_string().into()))
                    .map_err(|e| e.to_string())?;
                loop {
                    let v = recv(s)?;
                    if v["id"] == id {
                        if v["success"] == true {
                            return Ok(v["result"].clone());
                        }
                        return Err(format!("Home Assistant : {}", v["error"]));
                    }
                }
            };
        let prefs = call(&mut socket, 1, json!({"type":"energy/get_prefs"}))?;
        let info = call(&mut socket, 2, json!({"type":"energy/info"})).unwrap_or(json!({}));
        let mut groups: BTreeMap<&str, BTreeSet<String>> =
            ["solar", "export", "grid", "purchase", "revenue"]
                .into_iter()
                .map(|k| (k, BTreeSet::new()))
                .collect();
        for src in prefs["energy_sources"].as_array().into_iter().flatten() {
            if src["type"] == "solar" {
                if let Some(id) = src["stat_energy_from"].as_str() {
                    groups.get_mut("solar").unwrap().insert(id.into());
                }
            }
            if src["type"] == "grid" {
                for (flow, energy, cost, group, money) in [
                    (
                        "flow_from",
                        "stat_energy_from",
                        "stat_cost",
                        "grid",
                        "purchase",
                    ),
                    (
                        "flow_to",
                        "stat_energy_to",
                        "stat_compensation",
                        "export",
                        "revenue",
                    ),
                ] {
                    let flows = src[flow]
                        .as_array()
                        .cloned()
                        .filter(|x| !x.is_empty())
                        .unwrap_or_else(|| vec![src.clone()]);
                    for f in flows {
                        if let Some(id) = f[energy].as_str() {
                            groups.get_mut(group).unwrap().insert(id.into());
                            if let Some(c) = f[cost]
                                .as_str()
                                .or_else(|| info["cost_sensors"][id].as_str())
                            {
                                groups.get_mut(money).unwrap().insert(c.into());
                            }
                        }
                    }
                }
            }
        }
        let ids: BTreeSet<_> = groups.values().flatten().cloned().collect();
        if ids.is_empty() {
            return Err("Aucune source énergétique configurée".into());
        }
        let stats = call(
            &mut socket,
            3,
            json!({"type":"recorder/statistics_during_period","start_time":start.to_rfc3339(),"end_time":end.to_rfc3339(),"statistic_ids":ids,"period":"hour","types":["change"],"units":{"energy":"kWh"}}),
        )?;
        let mut times = vec![];
        let mut t = start;
        while t < end {
            times.push(t.timestamp());
            t += Duration::hours(1)
        }
        let mut rows: Vec<BTreeMap<String, Option<f64>>> = times
            .iter()
            .map(|_| groups.keys().map(|k| (k.to_string(), None)).collect())
            .collect();
        let mut present = false;
        for (kind, ids) in groups {
            for id in ids {
                for item in stats[&id].as_array().into_iter().flatten() {
                    let stamp = if let Some(n) = item["start"].as_f64() {
                        if n > 1e11 {
                            (n / 1000.) as i64
                        } else {
                            n as i64
                        }
                    } else if let Some(s) = item["start"].as_str() {
                        DateTime::parse_from_rfc3339(s)
                            .map(|d| d.timestamp())
                            .unwrap_or(i64::MIN)
                    } else {
                        i64::MIN
                    };
                    if let (Some(i), Some(v)) = (
                        times.iter().position(|t| *t == stamp),
                        item["change"].as_f64().filter(|v| v.is_finite()),
                    ) {
                        let cell = rows[i].get_mut(kind).unwrap();
                        *cell = Some(cell.unwrap_or(0.0) + v.max(0.0));
                        present = true;
                    }
                }
            }
        }
        if !present {
            return Err("Aucune statistique énergétique disponible".into());
        }
        Ok(rows)
    }
}
pub fn midnight(tz: Tz, date: NaiveDate) -> Result<DateTime<Tz>> {
    tz.from_local_datetime(&date.and_hms_opt(0, 0, 0).unwrap())
        .single()
        .ok_or_else(|| format!("Minuit local invalide : {date} {}", tz.name()))
}
pub fn parse_tz(s: &str) -> Result<Tz> {
    s.parse().map_err(|_| format!("Fuseau invalide : {s}"))
}
pub fn parsedate(s: &str) -> Result<NaiveDate> {
    NaiveDate::parse_from_str(s, "%Y-%m-%d").map_err(|e| e.to_string())
}
pub fn parsedatetime(s: &str, tz: Tz) -> Result<DateTime<Utc>> {
    if let Ok(v) = DateTime::parse_from_rfc3339(s) {
        Ok(v.with_timezone(&Utc))
    } else {
        let n = chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S")
            .map_err(|e| e.to_string())?;
        tz.from_local_datetime(&n)
            .single()
            .map(|d| d.with_timezone(&Utc))
            .ok_or("Heure locale ambiguë ou invalide".into())
    }
}

fn client() -> Result<Client> {
    Client::builder()
        .timeout(StdDuration::from_secs(25))
        .build()
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_days_respect_daylight_saving() {
        let zone: Tz = "Europe/Paris".parse().unwrap();
        for (date, hours) in [("2026-03-29", 23), ("2026-10-25", 25)] {
            let day = parsedate(date).unwrap();
            let start = midnight(zone, day).unwrap();
            let end = midnight(zone, day.succ_opt().unwrap()).unwrap();
            assert_eq!(
                (end.with_timezone(&Utc) - start.with_timezone(&Utc)).num_hours(),
                hours
            );
        }
    }
}
