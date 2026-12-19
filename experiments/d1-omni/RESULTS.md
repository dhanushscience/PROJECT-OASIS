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

# Product pick test (errand.rs `d1()` question, 24 cases, card order shuffled) - run_products.py

| Model | Right | Wrong at conf >= 0.6 | Median ms |
|---|---|---|---|
| D1-Omni 600M Q8_0, GTX 1650 (2026-12-19) | 16/24 | 3 (all "none" for a card that was there) | 111 |
| d1-2B Q8_0, llama.cpp b13514, CPU only (i5-9300H, 4 threads) | 23/24 | 0 | 4330 |

d1-2B on the same CPU: run.py 26/30 (87%), median 5167 ms; run_screen2.py 36/37 (97%), median 7887 ms
(two questions). A context of 8K instead of 128K gave the same time. GPU not tested.

d1-2B on the GTX 1650 (llama.cpp b13514, all layers, -c 8192 -np 1):

| Model | run_products.py | run.py | run_screen2.py | GPU memory |
|---|---|---|---|---|
| d1-2B Q8_0 | 23/24, median 366 ms | 26/30, 405 ms | 36/37, 594 ms | about 2 GB |
| d1-2B Q4_K_M | 23/24, median 174-196 ms | 27/30, 304 ms | 36/37, 461 ms | about 1.3 GB |

One question every 2 s (Q4_K_M): median 489 ms. Under non-stop load, after about 3 s, 3 calls in a
row take 3-6 s, then fast again (about every 15 s); GPU at 85 C and at its power limit; cause not found.
