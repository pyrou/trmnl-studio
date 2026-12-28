// Écran énergie TRMNL X, API du futur moteur décrite dans README.md.
fn config_timezone() { "Europe/Paris" }

fn text(value, x, y, size, bold, width, shade, align) {
    let style = if bold { "bold" } else { "regular" };
    let face = font("sans", size, style);
    if align == "center" || align == "right" {
        let layout = measure_text(value, face, width);
        if align == "center" { x -= layout.width / 2; }
        if align == "right" { x -= layout.width; }
        draw_text(layout, x, y, shade);
    } else {
        draw_text(value, face, x, y, shade, width);
    }
}

fn quantity(value) {
    if value == () { return "—"; }
    format_number(value, 1) + " kWh"
}
fn money(value) {
    if value == () { return "—"; }
    format_number(value, 2) + " €"
}
fn sum_or_missing(rows, key) {
    let total = 0.0;
    let present = false;
    for row in rows {
        let value = row[key];
        if is_number(value) { total += value; present = true; }
    }
    if present { total } else { () }
}
fn solar_used(rows, solar, exported) {
    if solar == () || exported == () { return (); }
    let used = 0.0;
    for row in rows {
        let production = if is_number(row.solar) { row.solar } else { 0.0 };
        let injected = if is_number(row["export"]) { row["export"] } else { 0.0 };
        used += max(0.0, production - injected);
    }
    used
}
fn bar(x, segments, maximum) {
    let y = 980;
    let total = 0.0;
    for segment in segments { if segment.value != () && segment.value > 0.0 { total += segment.value; } }
    for segment in segments {
        if segment.value == () || segment.value <= 0.0 { continue; }
        let h = to_int(510.0 * segment.value / maximum);
        if h <= 0 { continue; }
        rect(x, y - h, 190, h, segment.shade, 0);
        // Bordure de chaque segment.
        line(x, y - h, x + 190, y - h, 0, 2);
        line(x, y, x + 190, y, 0, 2);
        line(x, y - h, x, y, 0, 2);
        line(x + 190, y - h, x + 190, y, 0, 2);
        if h >= 65 && total > 0.0 {
            let color = if segment.shade < 128 { 255 } else { 0 };
            text(format_number(100.0 * segment.value / total, 0) + " %", x + 95, y - h / 2 - 20, 32, true, 180, color, "center");
        }
        y -= h;
    }
}
fn legend(x, y, shade, title) {
    rect(x, y, 30, 30, shade, 0);
    line(x, y, x + 30, y, 0, 2);
    line(x, y + 30, x + 30, y + 30, 0, 2);
    line(x, y, x, y + 30, 0, 2);
    line(x + 30, y, x + 30, y + 30, 0, 2);
    text(title, x + 45, y - 5, 27, false, 650, 0, "left");
}
fn render() {
    let now = now_in(config_timezone());
    let today = local_date(now, config_timezone());
    // Les sources configurées dans le tableau énergie HA déterminent les statistiques.
    let rows = [];
    let statistiques_disponibles = true;
    try {
        rows = energy_hourly(today, config_timezone());
    } catch (erreur) {
        if erreur != "Aucune statistique énergétique disponible" { throw erreur; }
        statistiques_disponibles = false;
    }
    let solar = sum_or_missing(rows, "solar");
    let exported = sum_or_missing(rows, "export");
    let grid = sum_or_missing(rows, "grid");
    let purchase = sum_or_missing(rows, "purchase");
    let revenue = sum_or_missing(rows, "revenue");
    let used = solar_used(rows, solar, exported);
    let home = ();
    if grid != () && used != () { home = grid + used; }
    clear(255);
    text("ÉNERGIE", 98, 60, 29, true, 500, 70, "left");
    text("Aujourd’hui", 98, 105, 76, true, 1000, 0, "left");
    text(format_date(today, "dd.MM.yyyy"), 1500, 94, 34, false, 300, 80, "left");
    line(98, 220, 1774, 220, 0, 3);
    text("PRODUCTION SOLAIRE", 625, 262, 38, true, 600, 0, "center");
    text("CONSOMMATION", 1247, 262, 38, true, 600, 0, "center");
    text(quantity(solar), 625, 322, 68, true, 600, 0, "center");
    text(quantity(home), 1247, 322, 68, true, 600, 0, "center");
    let maximum = 0.001;
    if solar != () { maximum = max(maximum, solar); }
    if home != () { maximum = max(maximum, home); }
    if solar != () && used != () && exported != () {
        bar(575, [#{value: used, shade: 50}, #{value: exported, shade: 155}], maximum);
    }
    if home != () { bar(1197, [#{value: used, shade: 100}, #{value: grid, shade: 215}], maximum); }
    line(250, 981, 1622, 981, 0, 3);
    text("Injecté au réseau", 540, 496, 28, false, 500, 0, "right");
    text(quantity(exported), 540, 537, 40, true, 500, 0, "right");
    text(money(revenue), 540, 590, 52, true, 500, 0, "right");
    text("Consommé sur place", 540, 798, 28, false, 500, 0, "right");
    text(quantity(used), 540, 840, 40, true, 500, 0, "right");
    text("Acheté au réseau", 1425, 496, 28, false, 350, 0, "left");
    text(quantity(grid), 1425, 537, 40, true, 350, 0, "left");
    text(money(purchase), 1425, 590, 52, true, 350, 0, "left");
    text("Depuis le solaire", 1425, 798, 28, false, 350, 0, "left");
    text(quantity(used), 1425, 840, 40, true, 350, 0, "left");
    draw_image("assets/power-grid.png", 260, 494, 42, 42);
    draw_image("assets/house.png", 210, 797, 42, 42);
    draw_image("assets/power-grid.png", 1680, 494, 42, 42);
    draw_image("assets/sunny.png", 1680, 797, 42, 42);
    line(100, 1080, 1772, 1080, 200, 2);
    legend(270, 1120, 50, "Solaire vers la maison");
    legend(1040, 1120, 100, "Consommé depuis le solaire");
    legend(270, 1190, 155, "Solaire injecté au réseau");
    legend(1040, 1190, 215, "Acheté au réseau");
    let note = if statistiques_disponibles { "Statistiques du jour · montants hors abonnement" } else { "Statistiques du jour indisponibles pour le moment" };
    text(note, 100, 1325, 24, false, 1100, 100, "left");
    text("MAJ " + format_time(now, config_timezone()), 1770, 1325, 24, false, 400, 100, "right");
}
render();
