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

# Screen test (fake mail window, text list of elements, 37 cases) - run_screen.py, run_screen2.py

| Variant | Result |
|---|---|
| One question, 16 options (6 emails + 9 buttons + none) | 24% (9/37) |
| Two steps: kind of action, then pick target | 24% overall, but see parts below |
| Step 2 alone: pick email among 6 (subject + sender) | 16/18. Misses: "first one", "last one" (position words) |
| Step 2 alone: pick button among 9 | 10/10 |
| Step 1 alone, with "none" option | 26/37 (buttons wrongly "none") |
| Step 1 alone, no "none" option, 4 kinds | 30/34. Misses: 4 button commands read as open_email |
| "Not possible" requests ("weather", "volume") | wrongly open_email, confidence up to 1.0 |

Latency: 70-230 ms per question on GPU; two steps = 140-400 ms. Odd spikes of 1-2 s seen.
Next/previous: rules in code (index +1 / -1) work; the model only needs to tell the kind.
Not tested: real screenshots (image input needs mmproj), real UI Automation text, "this/that" meaning the item under the cursor.
