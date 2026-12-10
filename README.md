# KeyLab

A fast, native desktop configurator for QMK keyboards that speak the VIA protocol. Changes are written straight to the keyboard's memory, so nothing needs to stay running once you're done.

![KeyLab keymap editor](docs/screenshot.png)

## Features

- **Keymap**: remap any key or rotary knob on any layer, with undo/redo, a live ACTIVE tag on the layer the keyboard is typing on, and a searchable keycode picker. You can also type keycodes such as `MO(1)` or `LT(2,KC_SPC)`.
- **Lighting**: RGB effects, speed and brightness, a color wheel, and per-key RGB painting on supported Keychron boards.
- **Macros**: write macros as text, or record them from the keyboard, with optional delays.
- **Performance**: USB polling rate, debounce, NKRO and Snap Click on boards running Keychron's QMK firmware.
- **Key tester**: see each key light up as you press it, with a running history, to check every switch works.
- **Profiles**: save your whole setup under a name, and switch profiles from the title bar in one click. When you change something, Save and Revert buttons appear next to the profile.
- **Automatic definitions**: KeyLab downloads the VIA definition for your board and caches it, so most keyboards work without loading a JSON file.

## Install

Download `KeyLab.exe` from the [Releases](https://github.com/MangoDevx/KeyLab/releases) page and run it. You can also download the zip, which contains the license files too.

The executable isn't code-signed yet, so Windows SmartScreen may warn the first time you run it. Choose **More info → Run anyway**.

## Build from source

You need [Rust](https://rustup.rs). `rust-toolchain.toml` pins the toolchain, and `rustup` installs it automatically.

```sh
git clone https://github.com/MangoDevx/KeyLab.git
cd KeyLab
cargo run --release
```

Run the tests with `cargo test`.

## License

KeyLab is released under the [MIT License](LICENSE). Its icons come from [Lucide](https://lucide.dev) and are covered by the [ISC License](assets/icons/LICENSE-LUCIDE).
