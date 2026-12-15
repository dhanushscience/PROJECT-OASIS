# D1-Omni 600M (Q8_0) decision test, 30 cases, 6 options each

| Variant | Accuracy | Median ms |
|---|---|---|
| Short descriptions + "none" option (CPU) | 70% | 232 |
| Same, GTX 1650 GPU | 70% | 117 |
| No "none" option, confidence >= 0.8 (CPU) | 73% | 230 |
| Long descriptions with example phrases (GPU) | 67% | 132 |
| Yes/no "is this a PC request" gate | not usable | - |

Notes
- Examples in descriptions did not help, even when they held the test phrases.
- Gate: "noul" values were tiny and did not separate classes ("what is the capital of France" 0.078 vs "turn it up a bit" 0.051).
- Main error: real operations answered "none". "asdf blah blah" -> dictate at confidence 1.0.
- Next ideas: fine-tune on OASIS requests; audio input (needs mmproj file).
