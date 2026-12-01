# К140УД12 (УД1208) in SchemKit, and a bandwidth-aware op-amp

*Added 2026-11-10, for the Polivoks Next V4 board.*

## Why

The Polivoks V4 filter is built from two К140УД12 (ALFA RPAR; the Soviet LM13600-class
dual OTA). Two things in the stock engine made a faithful board simulation impossible:

1. **There was no К140УД12 device at all.** The only amplifier was a bare VCVS
   (`V = A·(V+ − V−)`) with no bandwidth, so a filter loop built from it never rolled
   off and could not be judged.
2. **The op-amp had no bandwidth either.** `A = 2e5` flat to infinity.

With both fixed, the engine reproduces the behaviour the board actually shows — and
shows one thing the ideal-op-amp models could not: **the filter's resonance loop goes
unstable at 5–10 kHz** once the real gain-bandwidth products are in the circuit.

## The device

`ComponentKind::Ud1208`, eight pins in the К140УД12 SOIC-8 order
`BAL1, −IN, +IN, V−, BAL2, OUT, V+, ISET`.

In a deck:

```
U3 bal1 n3 n3p m12 bal2 u3out p12 iset3 UD1208
```

In a KiCad schematic the symbol is recognised by name (`УД1208`, `140УД12`, `AD623`,
`AD624`, `LM13600`, `LM13700`) and the pins are matched by their own pin names
(`BAL1`, `-IN`, `+IN`, `V-`, `BAL2`, `OUT`, `V+`, `ISET`).

Model parameters (defaults are the datasheet's 15 µA class):

| parameter | default | meaning |
|---|---|---|
| `ISET` | 15 µA | the bias class |
| `AU` | 50 000 | DC open-loop gain `A_U` |
| `F1` | 0.1 MHz | unity-gain frequency `f1` |
| `II` | 5 nA | input bias current |
| `RIN` | 1 TΩ | input resistance |
| `VSAT` | 10 V | accepted but **not modelled** (see below) |

The amplifier is built as a differential VCVS with one dominant pole at `F1/AU`
(2 Hz for the 15 µA class — the real chip's compensation capacitor is fixed and the
bias current sets the pole). The ISET pin is electrical: an
internal reference at the + rail and a 0.7 V element in series, so the pin reads
`V+ − 0.7 V` while bias flows and floats up to `V+` when it does not — the board
measures 11.30 V at 15 µA and 11.72 V at zero current.

**Known simplifications.** The output rails are not modelled. A soft limiter would
have to be a behavioural source, and the engine's AC analysis does not linearise
behavioural sources — the output would freeze at its DC value — so the models stay
linear. The real chip's transconductance follows the *actual* current
in the ISET pin. The model takes the bias as a parameter instead: making the gain
depend on a solved current turns the device into a nonlinear loop the solver has to
untangle, and it converged badly. Sweep `ISET` to study the bias classes.

## The op-amp

`ComponentKind::OpAmp` keeps its historic behaviour (a differential input resistance
plus a VCVS of gain `A`) when no `GBW` is given, so existing decks keep their numbers.
With `GBW` the stage gets the compensated single-pole response it really has
(`GBW`, `CP`, `II`, `RIN`): a TL072 symbol is given `GBW = 3 MHz`, `A = 2e5`,
`II = 60 nA`. The output rails are not modelled — a behavioural limiter would not
survive the AC linearisation.

## The board deck

`demos/polivoks_v4.cir` is the whole Polivoks V4 analog path as built after the
2026-11-10 repair (Rin shorted, THT 47 kΩ between IN− and OUT): input stage, summing
amplifier, both К140УД12 integrators, the notch, the mode switch, the output stage,
and the noise source modelled the way the board behaves (a clamped 9 V node, the
100 kΩ bias resistor, and a burst current standing in for the crackle the degraded
B–E junction produces).

```bash
./target/release/schemkit demos/polivoks_v4.cir                 # DC operating point
./target/release/schemkit demos/polivoks_v4.cir --ac 20 20k 300 # sweep
```

## What the board deck shows

With the real gain-bandwidth products in the loop, the filter's resonance grows with
frequency instead of rolling off: |HP| is 0.36 at 1 kHz, 16 at 5 kHz and 2·10³ at
10 kHz — the loop diverges at 5–10 kHz. The same circuit analysed with ideal
operational amplifiers (an infinite bandwidth) looks perfectly stable. **That
difference is the point of the model**: a board that has been judged against
ideal-amp results will pass every check and still self-oscillate.
