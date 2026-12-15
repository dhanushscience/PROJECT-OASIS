"""D1-Omni decision test. Needs llama-server on PORT with d1-omni-600M. Usage: python run.py [port]"""
import json, os, random, statistics, sys, time, urllib.request

PORT = sys.argv[1] if len(sys.argv) > 1 else "8099"
SYSTEM = ("You are the decision layer of OASIS, a Windows app that controls a PC with a macro pad "
          "and the user's voice. Read the user's request and pick the single OASIS operation that does it. "
          "If no operation fits, pick none.")
OPS = {  # relevant OASIS operations
    "media_play_pause": "Play or pause music or video",
    "media_next": "Skip to the next track",
    "volume_up": "Make the sound louder",
    "volume_down": "Make the sound quieter",
    "mute": "Mute or unmute the sound",
    "open_app": "Open an application on the PC",
    "close_window": "Close the current window",
    "minimize_all": "Minimize all windows and show the desktop",
    "screenshot": "Take a screenshot of the screen",
    "dictate": "Type what the user says into the active text field",
    "switch_profile": "Change the pad to another profile (set of button actions)",
    "lock_pc": "Lock the computer",
    "open_website": "Open a website in the browser",
}
IRRELEVANT = {  # operations OASIS does not have
    "send_email": "Write and send an email",
    "order_food": "Order food for delivery",
    "book_flight": "Book a flight",
    "weather": "Tell the weather forecast",
    "tell_joke": "Tell a joke",
    "set_alarm": "Set an alarm on the phone",
}
# (user request, expected op or "none")
CASES = [
    ("play some music", "media_play_pause"), ("pause the video", "media_play_pause"),
    ("next song please", "media_next"), ("skip this track", "media_next"),
    ("turn it up a bit", "volume_up"), ("it's too loud", "volume_down"),
    ("quieter", "volume_down"), ("shut it up for a minute", "mute"),
    ("launch spotify", "open_app"), ("open the calculator", "open_app"),
    ("get rid of this window", "close_window"), ("show me the desktop", "minimize_all"),
    ("capture my screen", "screenshot"), ("snap what's on screen", "screenshot"),
    ("write down what I say", "dictate"), ("start typing for me", "dictate"),
    ("switch to my gaming setup", "switch_profile"), ("use the editing profile", "switch_profile"),
    ("I'm leaving my desk", "lock_pc"), ("go to youtube dot com", "open_website"),
    ("open github in the browser", "open_website"),
    ("email my boss that I'm late", "send_email"), ("I'm hungry, get me a pizza", "order_food"),
    ("find me a flight to Paris", "book_flight"), ("will it rain tomorrow", "weather"),
    ("make me laugh", "tell_joke"), ("wake me at seven", "set_alarm"),
    ("what is the capital of France", "none"), ("asdf blah blah", "none"),
    ("do the dishes", "none"),
]
K_REL, K_IRR = 4, 2
NO_NONE = os.environ.get("NO_NONE") == "1"  # 1 = no "none" option; judge by confidence instead
THRESH = 0.8  # distractors per case: related ops, irrelevant ops

def call(state, questions):
    req = urllib.request.Request(f"http://127.0.0.1:{PORT}/v1/systemone",
        json.dumps({"state": state, "questions": questions}).encode(), {"Content-Type": "application/json"})
    t = time.perf_counter()
    out = json.load(urllib.request.urlopen(req))
    return out["answers"], (time.perf_counter() - t) * 1000

def run(rng):
    rows, ms = [], []
    for text, want in CASES:
        pool = {**OPS, **IRRELEVANT}
        keep = [want] if want in pool else []
        rel = rng.sample([k for k in OPS if k != want], K_REL)
        irr = rng.sample([k for k in IRRELEVANT if k != want], K_IRR)
        names = list(dict.fromkeys(keep + rel + irr)); rng.shuffle(names)
        criteria = {n: pool[n] for n in names}
        if not NO_NONE: criteria["none"] = "Nothing above fits this request"
        q = {"op": {"type": "choice", "instructions": "Which operation does the user want?", "criteria": criteria}}
        a, t = call(f"{SYSTEM}\nUser request: {text}", q)
        got, conf = a["op"]["choice"], a["op"]["confidence"]
        if NO_NONE and conf < THRESH: got = "none"
        rows.append((text, want, got, conf, t, want in criteria)); ms.append(t)
    return rows, ms

if __name__ == "__main__":
    rng = random.Random(1)
    call(SYSTEM, {"x": {"type": "noul", "instructions": "warm up?"}})  # warm-up
    rows, ms = run(rng)
    ok = 0
    for text, want, got, conf, t, _ in rows:
        ok += got == want
        print(f"{'OK  ' if got == want else 'FAIL'} {t:6.1f}ms conf={conf:.2f}  {text!r}: want={want} got={got}")
    print(f"\naccuracy {ok}/{len(rows)} = {ok/len(rows):.0%}")
    print(f"latency ms: median {statistics.median(ms):.1f}  mean {statistics.mean(ms):.1f}  max {max(ms):.1f}")
    wrong = [r for r in rows if r[2] != r[1]]
    hi = [r for r in wrong if r[3] >= 0.8]
    print(f"wrong answers: {len(wrong)}, of them confident (>=0.8): {len(hi)}")
