# Repository guide

The Home Assistant app, BYOS server, and Rhai screen editor live at the repository root. `src/` contains the server, engine, and interface; `templates/` contains the three included screens and their assets. Increment the app version in `config.yaml` when its contents change so Home Assistant can detect updates.

Preserve the calendar's full-screen TRMNL layout: five weeks by default, shaded weekends, week numbers, multiline titles with times below, and banners for all-day events.

Run tests with `cargo test --locked`.

Warn before changing a TRMNL's configuration: its cloud playlist will not be shown while it uses the local BYOS server. Home Assistant weather and calendar sources may themselves require Internet access.
