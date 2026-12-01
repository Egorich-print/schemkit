# Reference material for the device models

Sources used to build and check `crates/schemkit-core/src/devices.rs`:

| file | what it is | where it comes from |
|---|---|---|
| `140UD12.pdf` | ALFA RPAR К140УД12 datasheet — the source of the UD1208 model's parameters (ISET, A_U, f1, I_i, the 0.7 V ISET element, the BAL1/BAL2 balance resistor) | https://www.alfatriode.lv/eng/sc/K140ud12.pdf |
| `LM13600.cir` | National Semiconductor SPICE model of the American twin of К140УД12 — independent cross-check of the macro-model | https://ltwiki.org/files/LTspiceIV/Vendor%20List/National_Semiconductors/Spice/LM13600.cir |
| `LM13700.txt` | the same for the LM13700 variant | https://www.timstinchcombe.co.uk/synth/sspl/LM13700.txt |

The National models are © National Semiconductor; they are kept here as a reference
for checking our model, not as code.
