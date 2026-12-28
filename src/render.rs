use crate::ha::{self, HomeAssistant};
use chrono::{DateTime, Datelike, Duration, NaiveDate, Utc};
use fontdue::{Font, FontSettings};
use image::{DynamicImage, GrayImage, ImageEncoder, Luma};
use imageproc::drawing::{draw_filled_circle_mut, draw_filled_rect_mut, draw_line_segment_mut};
use rhai::{Array, Dynamic, Engine, EvalAltResult, ImmutableString, Map, Position, FLOAT, INT};
use serde_json::Value;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

type R<T> = Result<T, Box<EvalAltResult>>;
fn err(s: impl ToString) -> Box<EvalAltResult> {
    EvalAltResult::ErrorRuntime(s.to_string().into(), Position::NONE).into()
}
#[derive(Clone)]
struct Face {
    size: f32,
    primary: Arc<Font>,
    fallbacks: Vec<PathBuf>,
    cache: Arc<Mutex<HashMap<PathBuf, Arc<Font>>>>,
}
impl Face {
    fn font_for(&self, ch: char) -> Arc<Font> {
        if self.primary.lookup_glyph_index(ch) != 0 {
            return Arc::clone(&self.primary);
        }
        // Most emoji live in the upper plane; avoid loading the much larger
        // basic-plane fallback first when the upper font can render them.
        let paths: Vec<_> = if ch as u32 >= 0x10000 {
            self.fallbacks.iter().rev().collect()
        } else {
            self.fallbacks.iter().collect()
        };
        for path in paths {
            if let Ok(font) = cached_font(&self.cache, path) {
                if font.lookup_glyph_index(ch) != 0 {
                    return font;
                }
            }
        }
        Arc::clone(&self.primary)
    }
}
#[derive(Clone)]
struct Layout {
    width: INT,
    height: INT,
    lines: Vec<String>,
    face: Face,
}
fn load_font(path: &Path) -> Result<Arc<Font>, String> {
    let data = std::fs::read(path).map_err(|e| e.to_string())?;
    Font::from_bytes(data, FontSettings::default())
        .map(Arc::new)
        .map_err(|e| e.to_string())
}
fn cached_font(
    cache: &Mutex<HashMap<PathBuf, Arc<Font>>>,
    path: &Path,
) -> Result<Arc<Font>, String> {
    let mut fonts = cache.lock().map_err(|e| e.to_string())?;
    if let Some(font) = fonts.get(path) {
        return Ok(Arc::clone(font));
    }
    let font = load_font(path)?;
    fonts.insert(path.to_path_buf(), Arc::clone(&font));
    Ok(font)
}
fn find_font(dir: &Path, name: &str) -> Option<PathBuf> {
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        if path.file_name().and_then(|n| n.to_str()) == Some(name) {
            return Some(path);
        }
        if path.is_dir() {
            if let Some(found) = find_font(&path, name) {
                return Some(found);
            }
        }
    }
    None
}
fn measure(s: &str, face: &Face) -> f32 {
    s.chars()
        .filter(|c| *c != '\u{fe0f}' && *c != '\u{200d}')
        .map(|c| {
            let f = face.font_for(c);
            f.metrics(c, face.size).advance_width
        })
        .sum()
}
fn make_layout(text: &str, face: Face, width: INT) -> R<Layout> {
    if width <= 0 {
        return Err(err("Largeur de texte invalide"));
    }
    let mut lines = vec![];
    let mut current = String::new();
    for word in text.split_whitespace() {
        let candidate = if current.is_empty() {
            word.to_owned()
        } else {
            format!("{current} {word}")
        };
        if measure(&candidate, &face) <= width as f32 {
            current = candidate;
            continue;
        }
        if !current.is_empty() {
            lines.push(std::mem::take(&mut current));
        }
        for c in word.chars() {
            if !current.is_empty() && measure(&format!("{current}{c}"), &face) > width as f32 {
                lines.push(std::mem::take(&mut current));
            }
            current.push(c);
        }
    }
    if !current.is_empty() {
        lines.push(current)
    }
    if lines.is_empty() {
        lines.push(String::new())
    }
    let w = lines
        .iter()
        .map(|s| measure(s, &face).ceil() as INT)
        .max()
        .unwrap_or(0);
    let height = (face.size * 1.12).ceil() as INT * lines.len() as INT;
    Ok(Layout {
        width: w,
        height,
        lines,
        face,
    })
}
fn text_size(layout: &Layout) -> Map {
    let mut size = Map::new();
    size.insert("width".into(), layout.width.into());
    size.insert("height".into(), layout.height.into());
    size
}

fn draw_layout(canvas: &Mutex<GrayImage>, layout: &Layout, x: INT, y: INT, gray: INT) {
    let mut im = canvas.lock().unwrap();
    let lineheight = (layout.face.size * 1.12).ceil() as i32;
    for (i, line) in layout.lines.iter().enumerate() {
        let mut xx = x as f32;
        let baseline = y as i32 + i as i32 * lineheight + layout.face.size as i32;
        for ch in line
            .chars()
            .filter(|c| *c != '\u{fe0f}' && *c != '\u{200d}')
        {
            let f = layout.face.font_for(ch);
            let (m, bitmap) = f.rasterize(ch, layout.face.size);
            let top = baseline - m.height as i32 - m.ymin;
            for gy in 0..m.height {
                for gx in 0..m.width {
                    let px = xx as i32 + m.xmin + gx as i32;
                    let py = top + gy as i32;
                    if px >= 0 && py >= 0 && px < im.width() as i32 && py < im.height() as i32 {
                        let alpha = bitmap[gy * m.width + gx] as f32 / 255.;
                        let bg = im.get_pixel(px as u32, py as u32)[0] as f32;
                        im.put_pixel(
                            px as u32,
                            py as u32,
                            Luma([(bg * (1. - alpha) + gray.clamp(0, 255) as f32 * alpha) as u8]),
                        );
                    }
                }
            }
            xx += m.advance_width;
        }
    }
}
fn string(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}
fn num(v: &Value, key: &str) -> Dynamic {
    v.get(key)
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite())
        .map(Dynamic::from_float)
        .unwrap_or(Dynamic::UNIT)
}
fn map(fields: Vec<(&str, Dynamic)>) -> Dynamic {
    let mut m = Map::new();
    for (k, v) in fields {
        m.insert(k.into(), v);
    }
    m.into()
}
fn weather(v: &Value) -> Dynamic {
    let a = &v["attributes"];
    map(vec![
        ("condition", string(v, "state").into()),
        ("temperature", num(a, "temperature")),
        ("apparent_temperature", num(a, "apparent_temperature")),
        ("humidity", num(a, "humidity")),
        ("wind_speed", num(a, "wind_speed")),
        ("wind_speed_unit", string(a, "wind_speed_unit").into()),
    ])
}
fn forecast(v: &Value) -> Dynamic {
    let dt = v["datetime"]
        .as_str()
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map(|x| Dynamic::from(x.with_timezone(&Utc)))
        .unwrap_or(Dynamic::UNIT);
    map(vec![
        ("datetime", dt),
        (
            "condition",
            v["condition"]
                .as_str()
                .map(|v| Dynamic::from(v.to_string()))
                .unwrap_or(Dynamic::UNIT),
        ),
        ("templow", num(v, "templow")),
        ("temperature", num(v, "temperature")),
        (
            "precipitation_probability",
            num(v, "precipitation_probability"),
        ),
    ])
}
fn calendar_event(v: &Value, tz: chrono_tz::Tz) -> Option<Dynamic> {
    let start = v["start"]["dateTime"]
        .as_str()
        .or_else(|| v["start"]["date"].as_str())
        .or_else(|| v["start"].as_str())?;
    let end = v["end"]["dateTime"]
        .as_str()
        .or_else(|| v["end"]["date"].as_str())
        .or_else(|| v["end"].as_str())?;
    let all = !start.contains('T');
    let (a, b, da, db) = if all {
        let a = ha::parsedate(start).ok()?;
        let b = ha::parsedate(end).ok()?;
        if b <= a {
            return None;
        }
        (Dynamic::UNIT, Dynamic::UNIT, a, b)
    } else {
        let a = ha::parsedatetime(start, tz).ok()?;
        let b = ha::parsedatetime(end, tz).ok()?;
        if b <= a {
            return None;
        }
        let da = a.with_timezone(&tz).date_naive();
        let db = (b - Duration::nanoseconds(1))
            .with_timezone(&tz)
            .date_naive()
            .succ_opt()?;
        (Dynamic::from(a), Dynamic::from(b), da, db)
    };
    Some(map(vec![
        ("start_day", Dynamic::from(da)),
        ("end_day", Dynamic::from(db)),
        ("all_day", all.into()),
        ("start_at", a),
        ("end_at", b),
        (
            "summary",
            v["summary"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or("Sans titre")
                .to_owned()
                .into(),
        ),
    ]))
}
fn safe_asset(root: &Path, path: &str) -> R<PathBuf> {
    let name = path.strip_prefix("assets/").unwrap_or(path);
    if name.is_empty() || name.contains('/') || name.contains('\\') || name.starts_with('.') {
        return Err(err("Nom de ressource invalide"));
    }
    Ok(root.join("assets").join(name))
}

pub fn render(script: &str, dir: &Path, ha: HomeAssistant) -> Result<Vec<u8>, String> {
    let canvas = Arc::new(Mutex::new(GrayImage::from_pixel(1872, 1404, Luma([255]))));
    let root = dir.to_path_buf();
    let mut e = Engine::new();
    e.set_max_expr_depths(128, 128);
    e.set_max_operations(10_000_000);
    e.set_max_call_levels(128);
    e.register_type_with_name::<NaiveDate>("Date")
        .register_type_with_name::<DateTime<Utc>>("Instant")
        .register_type_with_name::<Face>("Font")
        .register_type_with_name::<Layout>("TextLayout");
    e.register_get("width", |x: &mut Layout| x.width)
        .register_get("height", |x: &mut Layout| x.height);
    macro_rules! order {
        ($t:ty) => {
            e.register_fn("==", |a: $t, b: $t| a == b)
                .register_fn("!=", |a: $t, b: $t| a != b)
                .register_fn("<", |a: $t, b: $t| a < b)
                .register_fn("<=", |a: $t, b: $t| a <= b)
                .register_fn(">", |a: $t, b: $t| a > b)
                .register_fn(">=", |a: $t, b: $t| a >= b);
        };
    }
    order!(NaiveDate);
    order!(DateTime<Utc>);
    e.register_fn("screen_width", || 1872_i64)
        .register_fn("screen_height", || 1404_i64);
    {
        let c = canvas.clone();
        e.register_fn("clear", move |v: INT| {
            for p in c.lock().unwrap().pixels_mut() {
                *p = Luma([v.clamp(0, 255) as u8]);
            }
        });
    }
    {
        let c = canvas.clone();
        e.register_fn(
            "line",
            move |x1: INT, y1: INT, x2: INT, y2: INT, gray: INT, thickness: INT| -> R<()> {
                if thickness < 1 || thickness > 100 {
                    return Err(err("Épaisseur invalide"));
                }
                let mut im = c.lock().unwrap();
                for i in 0..thickness {
                    draw_line_segment_mut(
                        &mut *im,
                        (x1 as f32, y1 as f32 + i as f32),
                        (x2 as f32, y2 as f32 + i as f32),
                        Luma([gray.clamp(0, 255) as u8]),
                    );
                }
                Ok(())
            },
        );
    }
    {
        let c = canvas.clone();
        e.register_fn(
            "rect",
            move |x: INT, y: INT, w: INT, h: INT, gray: INT, radius: INT| -> R<()> {
                if w <= 0 || h <= 0 || w > 10000 || h > 10000 || radius < 0 {
                    return Err(err("Dimensions de rectangle invalides"));
                }
                let mut im = c.lock().unwrap();
                let color = Luma([gray.clamp(0, 255) as u8]);
                let r = radius.min(w / 2).min(h / 2) as i32;
                let (x, y, w, h) = (x as i32, y as i32, w as i32, h as i32);
                if r == 0 {
                    draw_filled_rect_mut(
                        &mut *im,
                        imageproc::rect::Rect::at(x, y).of_size(w as u32, h as u32),
                        color,
                    )
                } else {
                    draw_filled_rect_mut(
                        &mut *im,
                        imageproc::rect::Rect::at(x + r, y).of_size((w - 2 * r) as u32, h as u32),
                        color,
                    );
                    draw_filled_rect_mut(
                        &mut *im,
                        imageproc::rect::Rect::at(x, y + r).of_size(w as u32, (h - 2 * r) as u32),
                        color,
                    );
                    for (cx, cy) in [
                        (x + r, y + r),
                        (x + w - r - 1, y + r),
                        (x + r, y + h - r - 1),
                        (x + w - r - 1, y + h - r - 1),
                    ] {
                        draw_filled_circle_mut(&mut *im, (cx, cy), r, color);
                    }
                }
                Ok(())
            },
        );
    }
    {
        let c = canvas.clone();
        let root = root.clone();
        e.register_fn(
            "draw_image",
            move |p: ImmutableString, x: INT, y: INT, w: INT, h: INT| -> R<()> {
                if w <= 0 || h <= 0 || w > 4096 || h > 4096 {
                    return Err(err("Dimensions d'image invalides"));
                }
                let path = safe_asset(&root, &p)?;
                let img = image::open(path)
                    .map_err(err)?
                    .resize_exact(w as u32, h as u32, image::imageops::FilterType::Lanczos3)
                    .to_rgba8();
                let mut dst = c.lock().unwrap();
                for (px, py, p) in img.enumerate_pixels() {
                    let xx = x + px as INT;
                    let yy = y + py as INT;
                    if xx >= 0 && yy >= 0 && xx < 1872 && yy < 1404 {
                        let a = p[3] as f32 / 255.;
                        let lum =
                            (0.2126 * p[0] as f32 + 0.7152 * p[1] as f32 + 0.0722 * p[2] as f32)
                                * a
                                + dst.get_pixel(xx as u32, yy as u32)[0] as f32 * (1. - a);
                        dst.put_pixel(xx as u32, yy as u32, Luma([lum as u8]));
                    }
                }
                Ok(())
            },
        );
    }
    {
        let root = root.clone();
        // A render can create many Face values at different sizes. The parsed
        // font is size independent and must be shared, especially Unifont.
        let cache = Arc::new(Mutex::new(HashMap::new()));
        let make_face =
            move |family: ImmutableString, size: INT, style: ImmutableString| -> R<Face> {
                if size <= 0 || size > 500 {
                    return Err(err("Taille de police invalide"));
                }
                let path = if family == "sans" {
                    let (variable, name) = if style == "bold" {
                        ("FONT_BOLD", "DejaVuSans-Bold.ttf")
                    } else if style == "regular" {
                        ("FONT_REGULAR", "DejaVuSans.ttf")
                    } else {
                        return Err(err("Style de police inconnu"));
                    };
                    std::env::var(variable)
                        .ok()
                        .or_else(|| {
                            find_font(Path::new("/usr/share/fonts"), name)
                                .map(|p| p.to_string_lossy().to_string())
                        })
                        .ok_or_else(|| err("Police système indisponible"))?
                } else {
                    safe_asset(&root, &family)?.to_string_lossy().to_string()
                };
                let primary = cached_font(&cache, Path::new(&path)).map_err(err)?;
                let mut fallbacks = Vec::new();
                for name in ["unifont.otf", "unifont_upper.otf"] {
                    if let Some(p) = find_font(Path::new("/usr/share/fonts"), name) {
                        fallbacks.push(p);
                    }
                }
                Ok(Face {
                    size: size as f32,
                    primary,
                    fallbacks,
                    cache: Arc::clone(&cache),
                })
            };
        let make_regular_face = make_face.clone();
        e.register_fn("font", make_face);
        e.register_fn(
            "font",
            move |family: ImmutableString, size: INT| -> R<Face> {
                make_regular_face(family, size, "regular".into())
            },
        );
    }
    e.register_fn("measure_text", |s: ImmutableString, f: Face, w: INT| {
        make_layout(&s, f, w)
    });
    {
        let c = canvas.clone();
        e.register_fn(
            "draw_text",
            move |layout: Layout, x: INT, y: INT, gray: INT| {
                draw_layout(&c, &layout, x, y, gray);
            },
        );
    }
    {
        let c = canvas.clone();
        e.register_fn(
            "draw_text",
            move |text: ImmutableString,
                  face: Face,
                  x: INT,
                  y: INT,
                  gray: INT,
                  width: INT|
                  -> R<Map> {
                let layout = make_layout(&text, face, width)?;
                draw_layout(&c, &layout, x, y, gray);
                Ok(text_size(&layout))
            },
        );
    }
    {
        let c = canvas.clone();
        e.register_fn(
            "draw_text",
            move |text: ImmutableString, face: Face, x: INT, y: INT, gray: INT| -> R<Map> {
                let layout = make_layout(&text, face, INT::MAX)?;
                draw_layout(&c, &layout, x, y, gray);
                Ok(text_size(&layout))
            },
        );
    }
    e.register_fn("today_in", |tz: ImmutableString| -> R<NaiveDate> {
        Ok(Utc::now()
            .with_timezone(&ha::parse_tz(&tz).map_err(err)?)
            .date_naive())
    });
    e.register_fn("now_in", |tz: ImmutableString| -> R<DateTime<Utc>> {
        ha::parse_tz(&tz).map_err(err)?;
        Ok(Utc::now())
    });
    e.register_fn(
        "local_date",
        |d: DateTime<Utc>, tz: ImmutableString| -> R<NaiveDate> {
            Ok(d.with_timezone(&ha::parse_tz(&tz).map_err(err)?)
                .date_naive())
        },
    );
    e.register_fn("date_add", |d: NaiveDate, n: INT| -> R<NaiveDate> {
        d.checked_add_signed(Duration::try_days(n).ok_or_else(|| err("Nombre de jours invalide"))?)
            .ok_or_else(|| err("Date hors plage"))
    });
    e.register_fn("date_diff", |a: NaiveDate, b: NaiveDate| (b - a).num_days());
    e.register_fn("date_day", |d: NaiveDate| d.day() as INT);
    e.register_fn("date_month", |d: NaiveDate| d.month() as INT);
    e.register_fn("weekday_monday_zero", |d: NaiveDate| {
        d.weekday().num_days_from_monday() as INT
    });
    e.register_fn("iso_week", |d: NaiveDate| d.iso_week().week() as INT);
    e.register_fn(
        "format_date",
        |d: NaiveDate, p: ImmutableString| -> R<String> {
            if p != "dd.MM.yyyy" {
                return Err(err("Format de date inconnu"));
            }
            Ok(d.format("%d.%m.%Y").to_string())
        },
    );
    e.register_fn(
        "format_time",
        |d: DateTime<Utc>, tz: ImmutableString| -> R<String> {
            Ok(d.with_timezone(&ha::parse_tz(&tz).map_err(err)?)
                .format("%H:%M")
                .to_string())
        },
    );
    e.register_fn("lower", |s: ImmutableString| s.to_lowercase());
    e.register_fn("is_number", |d: Dynamic| {
        d.is::<INT>()
            || d.clone()
                .try_cast::<FLOAT>()
                .map(|n| n.is_finite())
                .unwrap_or(false)
    });
    e.register_fn("format_number", |n: FLOAT, p: INT| -> R<String> {
        if !n.is_finite() || !(0..=6).contains(&p) {
            return Err(err("Nombre invalide"));
        }
        Ok(format!("{:.*}", p as usize, n).replace('.', ","))
    });
    e.register_fn("to_int", |n: FLOAT| -> R<INT> {
        if !n.is_finite() || n < INT::MIN as FLOAT || n >= (INT::MAX as FLOAT) {
            return Err(err("Nombre hors plage"));
        }
        Ok(n as INT)
    });
    {
        let h = ha.clone();
        e.register_fn("ha_state", move |entity: ImmutableString| -> R<Dynamic> {
            let value = h.entity_state(&entity).map_err(err)?;
            rhai::serde::to_dynamic(value).map_err(err)
        });
    }
    {
        let h = ha.clone();
        e.register_fn(
            "weather_state",
            move |entity: ImmutableString| -> R<Dynamic> {
                let v = h.state(&entity).map_err(err)?;
                if ["unknown", "unavailable", ""].contains(&v["state"].as_str().unwrap_or("")) {
                    return Err(err("Entité météo indisponible"));
                }
                Ok(weather(&v))
            },
        );
    }
    {
        let h = ha.clone();
        e.register_fn(
            "weather_forecasts",
            move |entity: ImmutableString, period: ImmutableString| -> R<Array> {
                if period != "daily" {
                    return Err(err("Période inconnue"));
                }
                Ok(h.forecast(&entity)
                    .map_err(err)?
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(forecast)
                    .collect())
            },
        );
    }
    {
        let h = ha.clone();
        e.register_fn(
            "calendar_events",
            move |entity: ImmutableString,
                  start: NaiveDate,
                  end: NaiveDate,
                  tz: ImmutableString|
                  -> R<Array> {
                let zone = ha::parse_tz(&tz).map_err(err)?;
                Ok(h.calendar(&entity, start, end, zone)
                    .map_err(err)?
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter_map(|v| calendar_event(v, zone))
                    .collect())
            },
        );
    }
    {
        let h = ha;
        e.register_fn(
            "energy_hourly",
            move |date: NaiveDate, tz: ImmutableString| -> R<Array> {
                let rows = h
                    .energy(date, ha::parse_tz(&tz).map_err(err)?)
                    .map_err(err)?;
                Ok(rows
                    .into_iter()
                    .map(|r| {
                        let mut m = Map::new();
                        for (k, v) in r {
                            m.insert(
                                k.into(),
                                v.map(Dynamic::from_float).unwrap_or(Dynamic::UNIT),
                            );
                        }
                        Dynamic::from(m)
                    })
                    .collect())
            },
        );
    }
    let _ = e.eval::<Dynamic>(script).map_err(|e| e.to_string())?;
    let im = DynamicImage::ImageLuma8(canvas.lock().unwrap().clone());
    let mut out = vec![];
    image::codecs::png::PngEncoder::new(&mut out)
        .write_image(
            im.as_bytes(),
            im.width(),
            im.height(),
            image::ExtendedColorType::L8,
        )
        .map_err(|e| e.to_string())?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parsed_font_is_reused_for_different_faces() {
        let font = find_font(Path::new("/usr/share/fonts"), "DejaVuSans.ttf")
            .or_else(|| {
                let path = PathBuf::from("/System/Library/Fonts/Supplemental/Arial.ttf");
                path.is_file().then_some(path)
            })
            .expect("a test font is required");
        let cache = Mutex::new(HashMap::new());
        let first = cached_font(&cache, &font).unwrap();
        let second = cached_font(&cache, &font).unwrap();
        assert!(Arc::ptr_eq(&first, &second));
        assert_eq!(cache.lock().unwrap().len(), 1);
    }
    #[test]
    fn fallback_is_loaded_only_when_needed() {
        let primary_path = find_font(Path::new("/usr/share/fonts"), "DejaVuSans.ttf")
            .or_else(|| {
                let path = PathBuf::from("/System/Library/Fonts/Supplemental/Arial.ttf");
                path.is_file().then_some(path)
            })
            .expect("a test font is required");
        let fallback_path = find_font(Path::new("/usr/share/fonts"), "DejaVuSans-Bold.ttf")
            .or_else(|| {
                let path = PathBuf::from("/System/Library/Fonts/Supplemental/Arial Bold.ttf");
                path.is_file().then_some(path)
            })
            .expect("a fallback font is required");
        let cache = Arc::new(Mutex::new(HashMap::new()));
        let face = Face {
            size: 20.0,
            primary: cached_font(&cache, &primary_path).unwrap(),
            fallbacks: vec![fallback_path.clone()],
            cache: Arc::clone(&cache),
        };
        face.font_for('A');
        assert!(!cache.lock().unwrap().contains_key(&fallback_path));
        face.font_for('\u{10ffff}');
        assert!(cache.lock().unwrap().contains_key(&fallback_path));
    }
    #[test]
    fn all_day_end_is_exclusive() {
        let v = serde_json::json!({"start":{"date":"2026-12-27"},"end":{"date":"2026-12-29"},"summary":"Congés"});
        let event = calendar_event(&v, ha::parse_tz("Europe/Paris").unwrap())
            .unwrap()
            .cast::<Map>();
        assert_eq!(
            event["end_day"].clone().cast::<NaiveDate>(),
            ha::parsedate("2026-12-29").unwrap()
        );
    }
    #[test]
    fn timed_end_at_midnight_does_not_occupy_next_day() {
        let v = serde_json::json!({"start":{"dateTime":"2026-12-27T23:00:00+01:00"},"end":{"dateTime":"2026-12-28T00:00:00+01:00"}});
        let event = calendar_event(&v, ha::parse_tz("Europe/Paris").unwrap())
            .unwrap()
            .cast::<Map>();
        assert_eq!(
            event["end_day"].clone().cast::<NaiveDate>(),
            ha::parsedate("2026-12-28").unwrap()
        );
    }
    #[test]
    fn bundled_scripts_compile() {
        let mut engine = Engine::new();
        engine.set_max_expr_depths(128, 128);
        for (name, script) in [
            ("calendar", include_str!("../templates/calendar.rhai")),
            ("energy", include_str!("../templates/energy.rhai")),
            ("weather", include_str!("../templates/weather.rhai")),
        ] {
            engine
                .compile(script)
                .unwrap_or_else(|error| panic!("{name}: {error}"));
        }
    }
    #[test]
    fn direct_text_matches_measured_layout_and_returns_dimensions() {
        let source = find_font(Path::new("/usr/share/fonts"), "DejaVuSans.ttf")
            .or_else(|| {
                let path = PathBuf::from("/System/Library/Fonts/Supplemental/Arial.ttf");
                path.is_file().then_some(path)
            })
            .expect("a test font is required");
        let dir = std::env::temp_dir().join(format!("trmnl-text-test-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        std::fs::copy(source, dir.join("assets/test.ttf")).unwrap();
        let ha = HomeAssistant::new().unwrap();
        let old = r#"
            let f = font("assets/test.ttf", 24, "regular");
            let layout = measure_text("Un texte suffisamment long", f, 100);
            draw_text(layout, 12, 20, 42);
        "#;
        let new = r#"
            let f = font("assets/test.ttf", 24, "regular");
            let expected = measure_text("Un texte suffisamment long", f, 100);
            let actual = draw_text("Un texte suffisamment long", f, 12, 20, 42, 100);
            if actual.width != expected.width || actual.height != expected.height { throw "dimensions incorrectes"; }
        "#;
        assert_eq!(
            render(old, &dir, ha.clone()).unwrap(),
            render(new, &dir, ha.clone()).unwrap()
        );
        let two_arguments = r#"
            let f = font("assets/test.ttf", 24);
            let layout = measure_text("Un texte suffisamment long", f, 100);
            draw_text(layout, 12, 20, 42);
        "#;
        assert_eq!(
            render(old, &dir, ha.clone()).unwrap(),
            render(two_arguments, &dir, ha.clone()).unwrap()
        );
        let no_width = r#"
            let f = font("assets/test.ttf", 24, "regular");
            let expected = measure_text("Un texte suffisamment long", f, 10000);
            let actual = draw_text("Un texte suffisamment long", f, -10000, -10000, 0);
            if actual.width != expected.width || actual.height != expected.height { throw "dimensions incorrectes"; }
        "#;
        render(no_width, &dir, ha.clone()).unwrap();
        let last_expression =
            r#"draw_text("texte", font("assets/test.ttf", 24, "regular"), 0, 0, 0);"#;
        render(last_expression, &dir, ha.clone()).unwrap();
        let invalid = r#"draw_text("texte", font("assets/test.ttf", 24, "regular"), 0, 0, 0, 0);"#;
        assert!(render(invalid, &dir, ha).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn drawing_produces_a_png_and_sandbox_rejects_bad_assets() {
        let h = HomeAssistant::new().unwrap();
        let png = render(
            "clear(255); rect(1,1,10,10,0,0);",
            Path::new("/tmp"),
            h.clone(),
        )
        .unwrap();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        assert!(render(
            "draw_image(\"../secret.png\",0,0,2,2);",
            Path::new("/tmp"),
            h
        )
        .is_err());
    }
}
