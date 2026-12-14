# UltraRig Black Box emulator probe

This is a native test of the real alpha 14.1 firmware, not a browser demo.
It uses [fm1-emu](https://github.com/joakimeriksson/fm1-emu) for the JieLi
AC791N CPU and peripherals. No firmware is included and nothing is written to
a physical pedal. The probe overlays the unmodified UltraRig app on stock
V17 flash in memory and uses the emulator's normal flash and boot paths.

Provide your own stock `BlackBox_017` `.fwsc` and the `a141pub_bb_app.bin`
from the [official UltraRig Linux archive](https://github.com/manuaguirre9/ultrarig/releases/tag/alpha14.1-blackbox).
The 022/023 app is not supported by this probe.

From the root of this fork:

```sh
git clone https://github.com/joakimeriksson/fm1-emu.git
git -C fm1-emu checkout --detach 59842cab93571ad73a763165e5e730c0c946f928
ln -s "$PWD/blackbox-probe/probe.rs" fm1-emu/crates/fm1-soc/examples/blackbox_probe.rs
FM1_RESET_TRACE=1 FM1_AUDIO_TRACE=1 cargo run \
    --manifest-path fm1-emu/Cargo.toml --release --locked -p fm1-soc \
    --example blackbox_probe -- /path/to/BlackBox_017.fwsc /path/to/a141pub_bb_app.bin
```

Reference SHA-256 values:

| Input | SHA-256 |
|---|---|
| Stock V17 `.fwsc` | `fa8e38dadf871c162e51b89d89a36d0117d93adca413a86516ad3f4dbaba9382` |
| UltraRig app | `952706b2efbd10438bb45f3e5e1a3264fef2c031c29465ddcd015da86daf4684` |

The firmware executes on both cores and starts triggering audio DMA, but
repeatedly requests a software reset (`PR_PWR`). In the reference run there
were 24 resets and 23 audio half-buffer events, with no LCD frames. The probe
exits nonzero. DMA activity does not establish that samples were processed.
The next step is to trace and fix the reset in the emulator, then verify that
known input samples pass through the firmware and respond to a preset change
before wiring the emulator to an AudioWorklet.
