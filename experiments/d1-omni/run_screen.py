"""D1-Omni screen test: pick a UI element from a fake mail window. Usage: python run_screen.py [port]"""
import statistics, sys
sys.argv = sys.argv[:1] + sys.argv[1:2]
from run import call

TOOLBAR = ["Reply", "Reply all", "Forward", "Delete", "Archive", "Mark as unread", "Report spam", "Search", "New mail"]
INBOXES = [
    ["Invoice 4821 overdue - Acme Billing", "Lunch on Friday? - Sarah Chen", "Your flight to Berlin is confirmed - Lufthansa",
     "Weekly team report - Mark Davis", "Password reset request - GitHub", "Photos from the trip - Mom"],
    ["Meeting moved to 3pm - Priya Nair", "Your order has shipped - Amazon", "Quarterly budget review - Finance Team",
     "Happy birthday! - Uncle Raj", "Security alert on your account - Google", "Newsletter: 10 tips for focus - Medium"],
]
# (inbox, currently open item index or None, command, expected element label)
CASES = [
    (0, None, "open the invoice one", "item1"), (0, None, "open the email from Sarah", "item2"),
    (0, None, "open the flight confirmation", "item3"), (0, None, "open the weekly report", "item4"),
    (0, None, "open the password reset", "item5"), (0, None, "open the photos from mom", "item6"),
    (0, None, "open the first one", "item1"), (0, None, "open the third email", "item3"),
    (0, None, "open the last one", "item6"), (0, None, "open the one from GitHub", "item5"),
    (1, None, "open the meeting email", "item1"), (1, None, "open the amazon one", "item2"),
    (1, None, "open the budget review", "item3"), (1, None, "open the birthday message", "item4"),
    (1, None, "open the security alert", "item5"), (1, None, "open the one from medium", "item6"),
    (1, None, "open the second one", "item2"), (1, None, "open the one about my order", "item2"),
    # navigation relative to what is open
    (0, 2, "not this one, next", "item3"), (0, 3, "next one", "item4"), (0, 4, "go back to the previous one", "item3"),
    (1, 1, "no, the next one", "item2"), (1, 4, "not this one, the one before", "item3"), (1, 5, "skip this, next please", "item6"),
    # toolbar actions
    (0, 1, "delete that", "Delete"), (0, 1, "reply to this", "Reply"), (0, 2, "forward it", "Forward"),
    (0, 3, "archive this email", "Archive"), (0, 4, "this is spam", "Report spam"), (0, 1, "reply to everyone", "Reply all"),
    (1, 2, "mark it as unread", "Mark as unread"), (1, 1, "get rid of this", "Delete"), (1, 3, "write a new email", "New mail"),
    (1, 1, "click on search", "Search"),
    # not possible on this screen
    (0, 1, "turn up the volume", "none"), (0, 1, "what's the weather", "none"), (1, None, "open the email from the dentist", "none"),
]

def build(inbox, opened):
    cr = {f"item{i+1}": f"Email in the list, position {i+1}: {s}" for i, s in enumerate(INBOXES[inbox])}
    cr.update({b: f"Toolbar button: {b}" for b in TOOLBAR})
    cr["none"] = "Nothing on this screen matches"
    names = [s for s in INBOXES[inbox]]
    state = "Screen: a mail app. Inbox list, top to bottom: " + " | ".join(f"{i+1}. {n}" for i, n in enumerate(names))
    state += f". Currently open: email {opened} ({names[opened-1]})." if opened else ". No email is open."
    return state, cr

def nav(want, opened, cmd):  # "next/previous" cases: expected is the target item, already resolved above
    return want

if __name__ == "__main__":
    call("warm", {"x": {"type": "noul", "instructions": "warm"}})
    rows, ms = [], []
    for inbox, opened, cmd, want in CASES:
        state, cr = build(inbox, opened)
        a, t = call(f"{state}\nUser said: {cmd}",
                    {"t": {"type": "choice", "instructions": "Which screen element should be clicked for what the user said?", "criteria": cr}})
        got, conf = a["t"]["choice"], a["t"]["confidence"]
        rows.append((cmd, want, got, conf, t)); ms.append(t)
        print(f"{'OK  ' if got == want else 'FAIL'} {t:6.1f}ms conf={conf:.2f} {cmd!r}: want={want} got={got}")
    ok = sum(r[1] == r[2] for r in rows)
    groups = {"open item": rows[:18], "next/previous": rows[18:24], "toolbar": rows[24:34], "not possible": rows[34:]}
    for g, rs in groups.items(): print(f"  {g}: {sum(r[1]==r[2] for r in rs)}/{len(rs)}")
    print(f"accuracy {ok}/{len(rows)} = {ok/len(rows):.0%}; latency median {statistics.median(ms):.0f} ms, max {max(ms):.0f} ms")
