# TRMNL Studio

TRMNL Studio is a Home Assistant app for creating Rhai screens, managing their images and fonts, and organizing a local BYOS playlist for TRMNL devices.

![TRMNL device displaying the energy dashboard](docs/images/trmnl-energy.png)

- [User guide](DOCS.md): configuration, resources, previews, and connecting a TRMNL.
- [Rhai templates and images](templates/): the included calendar, energy, and weather screens.
- [Precompiled images](PRECOMPILED.md): building and publishing Docker images.

Switching a TRMNL to the local BYOS server replaces its cloud playlist for as long as it uses that server. Read the user guide before changing its configuration.

## Devices and battery

BYOS devices are detected when they make authenticated requests. In Studio, the **Devices** section lets you identify and rename them. The model, firmware, resolution, and measurements shown depend on the headers sent by each device.

To expose devices and sensors in Home Assistant, first configure the MQTT integration and a broker with MQTT discovery enabled. Studio publishes through the Home Assistant MQTT service at startup, every five minutes, and on each device contact. The latest values are retained and do not imply that a device is currently online; check its last contact sensor.

The battery percentage reported by the device takes precedence. If only a voltage between 2.5 and 4.5 V is available, an approximate percentage is estimated linearly between 3.0 V and 4.2 V. This estimate does not account for TRMNL model-specific discharge curves. The sensor's `source` attribute is `device` or `estimated_from_voltage`. Data is updated only when the device contacts Studio.

The playlist is shared: multiple devices currently share its progression.

## Development

```sh
cargo test --locked
```
