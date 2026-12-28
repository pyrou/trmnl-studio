// Écran météo TRMNL X, API du futur moteur décrite dans README.md.
fn config_entity() { "weather.paris" }
fn config_location() { "Paris" }
fn config_timezone() { "Europe/Paris" }

fn label(condition) {
    let names = #{ sunny: "Ensoleillé", "clear-night": "Nuit dégagée",
        partlycloudy: "Éclaircies", cloudy: "Couvert", rainy: "Pluie",
        pouring: "Fortes pluies", snowy: "Neige", "snowy-rainy": "Pluie et neige",
        lightning: "Orage", "lightning-rainy": "Orage et pluie", fog: "Brouillard",
        windy: "Vent", "windy-variant": "Vent et nuages", hail: "Grêle",
        exceptional: "Conditions exceptionnelles" };
    if condition == () || condition == "" { return "Indisponible"; }
    if names.contains(condition) { return names[condition]; }
    condition
}

fn icon_path(condition) {
    switch condition {
        "sunny" => "assets/sunny.png", "clear-night" => "assets/clear-night.png",
        "partlycloudy" => "assets/partlycloudy.png", "cloudy" => "assets/cloudy.png",
        "rainy" => "assets/rainy.png", "pouring" => "assets/pouring.png",
        "snowy" | "snowy-rainy" => "assets/snowy.png",
        "lightning" | "lightning-rainy" => "assets/lightning-rainy.png",
        "fog" => "assets/fog.png", "windy" | "windy-variant" => "assets/windy.png",
        "hail" => "assets/hail.png", _ => "assets/unknown.png"
    }
}

fn icon(condition, x, y, size) {
    draw_image(icon_path(condition), x, y, size, size);
}

fn text(value, x, y, size, bold, width, shade) {
    let style = if bold { "bold" } else { "regular" };
    draw_text(value, font("sans", size, style), x, y, shade, width);
}

fn number(value, suffix, digits) {
    if !is_number(value) { return "—"; }
    format_number(value, digits) + suffix
}

fn forecast_for(forecasts, day) {
    for forecast in forecasts {
        if forecast.datetime != () && local_date(forecast.datetime, config_timezone()) == day { return forecast; }
    }
    ()
}

fn forecast_row(forecasts, day, heading, y) {
    text(heading, 90, y, 25, true, 500, 100);
    let forecast = forecast_for(forecasts, day);
    if forecast == () {
        text("Prévisions indisponibles", 90, y + 52, 32, false, 700, 80);
        return;
    }
    icon(forecast.condition, 90, y + 45, 105);
    text(label(forecast.condition), 220, y + 55, 34, true, 620, 0);
    text("MIN", 900, y + 32, 21, true, 200, 100);
    text(number(forecast.templow, "°", 0), 900, y + 62, 50, true, 200, 0);
    text("MAX", 1160, y + 32, 21, true, 200, 100);
    text(number(forecast.temperature, "°", 0), 1160, y + 62, 50, true, 200, 0);
    text("PLUIE", 1420, y + 32, 21, true, 200, 100);
    text(number(forecast.precipitation_probability, " %", 0), 1420, y + 65, 40, true, 250, 0);
}

fn render() {
    let state = weather_state(config_entity());
    let forecasts = weather_forecasts(config_entity(), "daily");
    let now = now_in(config_timezone());
    let today = local_date(now, config_timezone());
    clear(255);
    text("MÉTÉO", 85, 55, 28, true, 500, 90);
    text(config_location(), 85, 102, 65, true, 900, 0);
    text(format_date(today, "dd.MM.yyyy"), 1480, 100, 30, false, 300, 80);
    line(85, 210, 1787, 210, 0, 3);
    icon(state.condition, 100, 260, 350);
    line(505, 270, 505, 650, 200, 3);
    text(number(state.temperature, "°", 0), 560, 278, 160, true, 520, 0);
    text("TEMPÉRATURE ACTUELLE", 570, 485, 24, true, 500, 95);
    text("RESSENTI", 1120, 300, 24, true, 250, 95);
    text(number(state.apparent_temperature, "°", 0), 1120, 340, 66, true, 250, 0);
    text("HUMIDITÉ", 1450, 300, 24, true, 250, 95);
    text(number(state.humidity, " %", 0), 1450, 340, 66, true, 300, 0);
    text(label(state.condition), 1120, 480, 39, true, 620, 0);
    text("Vent  " + number(state.wind_speed, " " + state.wind_speed_unit, 1), 1120, 540, 27, false, 620, 80);
    line(85, 700, 1787, 700, 190, 2);
    forecast_row(forecasts, today, "AUJOURD’HUI", 760);
    forecast_row(forecasts, date_add(today, 1), "DEMAIN", 965);
    line(85, 1320, 1787, 1320, 200, 2);
    text("Home Assistant · mise à jour " + format_time(now, config_timezone()), 90, 1350, 21, false, 1300, 100);
}
render();
