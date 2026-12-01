<div align="center">

# ResoSilk

Dynamic resonance suppressor (VST3) written in Rust.

</div>

![ResoSilk](docs/img/resosilk.jpg)

ResoSilk finds the resonances of a signal while it plays and cuts them on the fly: harsh upper mids, whistling esses, ringing drum modes, boomy notes. Instead of one static EQ it is hundreds of narrow, ever-moving notches that only dig in where a frequency pokes out of the surrounding spectrum, and only as long as it does. The rest of the sound is left alone.

## Controls

| Section | Control | What it does |
|---|---|---|
| MAIN | SOFT / HARD | Soft: transparent, lets transients through (a broadband onset holds new cuts back for one window, so drum attacks pass while their ring is still cut), barely depends on level. Hard: stronger and level dependent (loud resonances are hit harder). The other controls scale differently in each mode. |
| | DEPTH | How much is taken away (0 … 20). Not an absolute dB value: cuts can reach 60 dB. |
| | SHARPNESS | Width of the cuts (0 … 10): high = narrow and deep (ringing, whistles), low = broad (general build-up). |
| | SELECTIVITY | Threshold of what counts as a resonance (0 … 10): high = only the most prominent peaks, low = nearly everything that pokes out. |
| SPEED | ATTACK / RELEASE | How fast cuts appear and let go (0.5 … 100 ms / 5 … 500 ms). Frequency dependent: faster in the highs, slower in the lows. Slow attack lets transients through; slow attack and release turn ResoSilk into a tonal balancer. |
| Graph | | Incoming spectrum (filled), outgoing spectrum (line) and the cuts hanging from the top (rose). All real, measured values: the spectrum is calibrated in dBFS (a sine reads its own level at its own frequency; a 4x zero-padded analysis shows the true shape between FFT bins), and the cuts are the gain really applied to the audio, mix included. Hover for frequency, level and cut under the cursor. The lavender line is the band editor's sensitivity curve; shaded areas are not processed. |
| | nodes | Drag = frequency and sensitivity · Ctrl/Cmd-drag = Q · wheel = Q · Ctrl/Cmd-wheel = band balance · Shift = fine · double-click = on / off · right-click = type / slope menu · Alt-drag = listen while dragging · Shift-click or drag a box on the graph to select several nodes: they move together, right-click enables / disables / retypes them all |
| | square (lower left) | Hide / show the band controls |
| BAND EDITOR | LOW CUT / HIGH CUT | No processing below / above the frequency; slope 6, 12, 24 or 48 dB/oct |
| | BAND 1 … 4 | Peak, Low shelf, High shelf, Band shelf, Band reject (no processing in the band), Tilt. FREQ (type "6300", "6k3" or "6,3k"), SENS (more or less processing there), Q, BALANCE (stereo focus of the band). |
| | headphones | Band listen: hear only what this band takes away (or, with the option in ☰, the dry signal of the band's region) |
| STEREO | L/R · M/S | Process left/right or mid/side |
| | LINK | 100 %: both channels are analysed together and get the same cuts; 0 %: dual mono |
| | BALANCE | Focus the processing on one channel (L or R, M or S) |
| OUTPUT | MIX | Wet / dry; while you turn it, the deepest cut you really get at that mix is shown |
| | TRIM | Gain of the processed signal only, for fair A/B |
| | DELTA | Hear what is taken away (also usable as an effect). Right-click locks it, so loading presets does not change it. |
| | SIDECHAIN | Detect from the external side-chain input; the headphones button listens to it |
| QUALITY | RES | ECO / HIGH / ULTRA: how often the cuts are updated (CPU vs. smoothness on fast material) |
| | OVER | 1x / 2x / 4x: finer frequency resolution of the cuts (better lows, smoother at high sharpness) |
| | WIN | SHORT / NORM / LONG analysis window (≈21 / 43 / 85 ms latency at 48 kHz, reported to the host) |
| | BOUNCE | Quality used when the host renders offline; "Copy to all instances" gives every ResoSilk in the session the same bounce quality |
| Header | presets | Factory and user presets: ‹ › or ↑ ↓ to step, click the name to browse and search by name, tag or folder. In the list: OK, Cancel (back to what you had before browsing), Set as default (new instances start with it), Open folder (import / organise). SAVE stores your own in `Documents/ResoSilk/Presets`, with tags and an optional folder (`Folder/Name`). |
| | A / B | Two settings to compare; A›B copies the current one to the other slot |
| | undo / redo | Every change, separately for A and B |
| | ☰ | Reduction graph range (6 / 12 / 30 dB), optional 4.5 dB/oct spectrum tilt (off by default = true dBFS), quality lock (presets keep your quality), window size (80 … 150 %), auto band listen, dry signal for band listen, tooltips, shortcuts |
| | ⏻ | Soft bypass (latency compensated) |

Input trim is a hidden parameter: automate it from the host.

## How it works

The audio is cut into overlapping windows. In each window the spectrum of the detection signal (the input or the side chain) is smoothed finely (how finely is set by SHARPNESS) and compared with its own broad envelope; whatever sticks out above the envelope by more than the SELECTIVITY threshold, plus the band editor's sensitivity, becomes a cut, scaled by DEPTH (and in HARD mode also by level). The cuts follow ATTACK and RELEASE per frequency, are smoothed into a short, artefact-free filter and applied to the audio; the windows are added back together. At zero depth the output is the input, bit-exact apart from the latency.

## Build

```
cargo xtask bundle -p resosilk --release
```

The VST3 bundle is written to `target/bundled/ResoSilk.vst3`. Prebuilt bundles for Linux, Windows and macOS are on the Releases page.

## License

MIT
