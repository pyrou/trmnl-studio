// Prototype : le contrat des fonctions fournies par le moteur est décrit dans README.md.
// Tout est configurable ici, sans fichier YAML.
// Ajouter ici les autres entités calendrier disponibles dans Home Assistant.
fn config_calendars() { ["calendar.famille"] }
fn config_timezone() { "Europe/Paris" }
fn config_weeks() { 5 }

fn config_days() { ["lun.", "mar.", "mer.", "jeu.", "ven.", "sam.", "dim."] }
fn config_months() { ["", "janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre"] }

// Tri stable par insertion : les bandeaux longs commencent en premier à date égale.
fn span_before(a, b) {
    if a.start != b.start { return a.start < b.start; }
    if a.stop - a.start != b.stop - b.start { return a.stop - a.start > b.stop - b.start; }
    lower(a.event.summary) < lower(b.event.summary)
}

fn lanes_for_week(events, first) {
    let spans = [];
    let end = date_add(first, 7);
    for event in events {
        if !event.all_day || event.start_day >= end || event.end_day <= first { continue; }
        let start = max(0, date_diff(first, event.start_day));
        let stop = min(7, date_diff(first, event.end_day));
        let span = #{ start: start, stop: stop, event: event };
        let pos = 0;
        while pos < spans.len() && !span_before(span, spans[pos]) { pos += 1; }
        spans.insert(pos, span);
    }
    let lanes = [];
    for span in spans {
        let placed = false;
        for lane_index in 0..lanes.len() {
            let free = true;
            for other in lanes[lane_index] {
                if span.start < other.stop && span.stop > other.start { free = false; break; }
            }
            if free { lanes[lane_index].push(span); placed = true; break; }
        }
        if !placed { lanes.push([span]); }
    }
    lanes
}

fn time_label(event, day) {
    let starts = local_date(event.start_at, config_timezone()) == day;
    let ends = local_date(event.end_at, config_timezone()) == day;
    if starts && ends { return format_time(event.start_at, config_timezone()) + " - " + format_time(event.end_at, config_timezone()); }
    if starts { return format_time(event.start_at, config_timezone()) + " →"; }
    if ends { return "→ " + format_time(event.end_at, config_timezone()); }
    ""
}

fn timed_before(a, b) {
    if a.start_at != b.start_at { return a.start_at < b.start_at; }
    lower(a.summary) < lower(b.summary)
}

fn timed_for_day(events, day) {
    let result = [];
    for event in events {
        if event.all_day || event.start_day > day || event.end_day <= day { continue; }
        let pos = 0;
        while pos < result.len() && !timed_before(event, result[pos]) { pos += 1; }
        result.insert(pos, event);
    }
    result
}

// Prépare chaque semaine entièrement avant d'attribuer les hauteurs.
fn prepare_week(events, first, cw, title_font, time_font) {
    let lanes = [];
    let lane_height = 0;
    for lane in lanes_for_week(events, first) {
        let items = [];
        let height = 0;
        for span in lane {
            let width = (span.stop - span.start) * cw - 28;
            let layout = measure_text(span.event.summary, title_font, width);
            height = max(height, layout.height + 10);
            items.push(#{ start: span.start, stop: span.stop, layout: layout });
        }
        lanes.push(#{ items: items, height: height });
        lane_height += height + 5;
    }
    let days = [];
    let largest_day = 0;
    for col in 0..7 {
        let day = date_add(first, col);
        let entries = [];
        let total = 0;
        for event in timed_for_day(events, day) {
            let title = measure_text(event.summary, title_font, cw - 39);
            let label = time_label(event, day);
            let time = ();
            let height = title.height + 5;
            if label != "" {
                time = measure_text(label, time_font, cw - 39);
                height += time.height;
            }
            entries.push(#{ title: title, time: time, height: height });
            total += height;
        }
        largest_day = max(largest_day, total);
        days.push(entries);
    }
    // Réserver un indicateur quand le contenu ne peut pas être affiché.
    #{ first: first, lanes: lanes, days: days, desired: 63 + lane_height + largest_day + 28 }
}

// Attribution progressive en pixels : chaque semaine reçoit au minimum min_height ;
// l'espace restant va à celles qui en ont besoin, jusqu'à leur hauteur souhaitée.
fn allocate_heights(weeks, available, min_height) {
    let heights = [];
    let base = min(min_height, available / weeks.len());
    for week in weeks { heights.push(base); }
    let remaining = available - base * weeks.len();
    while remaining > 0 {
        let changed = false;
        for i in 0..weeks.len() {
            if remaining == 0 { break; }
            if heights[i] < weeks[i].desired {
                heights[i] += 1; remaining -= 1; changed = true;
            }
        }
        if !changed { break; }
    }
    // Si tout le contenu tient, répartir l'espace inutilisé uniformément.
    let index = 0;
    while remaining > 0 {
        heights[index] += 1; remaining -= 1;
        index = (index + 1) % weeks.len();
    }
    heights
}

fn draw_week(week, y, height, cw, width, today, regular, title_font, time_font, small_font) {
    let bottom = y + height;
    line(0, y, width, y, 195, 2);
    let week_label = "W" + iso_week(week.first);
    let badge = measure_text(week_label, regular, cw - 8);
    rect(0, y + 1, badge.width + 13, 30, 0, 3);
    draw_text(badge, 5, y + 2, 255);
    for col in 0..7 {
        let day = date_add(week.first, col);
        let x = col * cw;
        let day_text = measure_text("" + date_day(day), regular, cw - 10);
        if day == today {
            rect(x + cw - 57, y + 8, 47, 47, 0, 7);
            draw_text(day_text, x + cw - 33 - day_text.width / 2, y + 16, 255);
        } else {
            draw_text(day_text, x + cw - day_text.width - 22, y + 17, 75);
        }
        if date_day(day) == 1 {
            draw_text(config_months()[date_month(day)], title_font, x + 7, y + 17, 110, cw - 75);
        }
    }
    let yy = y + 63;
    let hidden = [0, 0, 0, 0, 0, 0, 0];
    let starts = [yy, yy, yy, yy, yy, yy, yy];
    // Dès qu'une rangée de bandeaux ne tient plus, les suivantes sont masquées.
    let hiding = false;
    for lane in week.lanes {
        if hiding || yy + lane.height > bottom - 28 {
            hiding = true;
            for item in lane.items { for col in item.start..item.stop { hidden[col] += 1; } }
            continue;
        }
        for item in lane.items {
            rect(item.start * cw + 6, yy, (item.stop - item.start) * cw - 12, lane.height - 2, 55, 6);
            draw_text(item.layout, item.start * cw + 14, yy + 5, 255);
            for col in item.start..item.stop { starts[col] = yy + lane.height + 5; }
        }
        yy += lane.height + 5;
    }
    for col in 0..7 {
        let x = col * cw;
        let cursor = starts[col];
        let entries = week.days[col];
        let total = 0;
        for entry in entries { total += entry.height; }
        let needs_overflow = hidden[col] > 0 || cursor + total > bottom - 5;
        let limit = bottom - if needs_overflow { 28 } else { 5 };
        let shown = 0;
        for entry in entries {
            if cursor + entry.height > limit { break; }
            rect(x + 7, cursor + 2, 7, max(1, entry.height - 7), 105, 3);
            draw_text(entry.title, x + 29, cursor, 10);
            cursor += entry.title.height;
            if entry.time != () {
                draw_text(entry.time, x + 29, cursor, 160);
                cursor += entry.time.height;
            }
            cursor += 5;
            shown += 1;
        }
        let count = hidden[col] + entries.len() - shown;
        if count > 0 {
            draw_text("+" + count + " événement(s)", small_font, x + 15, bottom - 25, 90, cw - 30);
        }
    }
}

fn render() {
    let regular = font("sans", 23, "regular");
    let weekday_font = font("sans", 27, "regular");
    let title_font = font("sans", 21, "bold");
    let time_font = font("sans", 19, "regular");
    let small_font = font("sans", 17, "regular");
    let width = screen_width();
    let height = screen_height();
    let head = 71;
    let cw = width / 7;
    let today = today_in(config_timezone());
    let first = date_add(today, -weekday_monday_zero(today));
    let end = date_add(first, config_weeks() * 7);
    // Le moteur normalise les événements HA, y compris les fuseaux et fins exclusives.
    let events = [];
    for entity in config_calendars() {
        for event in calendar_events(entity, first, end, config_timezone()) {
            events.push(event);
        }
    }
    let weeks = [];
    for row in 0..config_weeks() {
        weeks.push(prepare_week(events, date_add(first, row * 7), cw, title_font, time_font));
    }
    let heights = allocate_heights(weeks, height - head, 125);
    clear(255);
    rect(0, 0, width, head, 220, 0);
    for col in 0..7 {
        let x = col * cw;
        if col >= 5 { rect(x, head, cw, height - head, 237, 0); }
        let label = measure_text(config_days()[col], weekday_font, cw - 10);
        draw_text(label, x + cw - label.width - 18, 19, 0);
        line(x, head, x, height, 195, 2);
    }
    line(width - 1, head, width - 1, height, 195, 2);
    let y = head;
    for row in 0..config_weeks() {
        draw_week(weeks[row], y, heights[row], cw, width, today, regular, title_font, time_font, small_font);
        y += heights[row];
    }
    line(0, height - 1, width, height - 1, 195, 2);
}

render();
