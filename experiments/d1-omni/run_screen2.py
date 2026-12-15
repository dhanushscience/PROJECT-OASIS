"""Two-step screen test: step 1 picks the kind of action, step 2 picks the target among few options."""
import statistics, sys
sys.argv = sys.argv[:1] + sys.argv[1:2]
from run import call
from run_screen import CASES, INBOXES, TOOLBAR

KINDS = {"open_email": "Open an email from the list by its subject, sender or position",
         "next_email": "Go to the next email after the open one", "previous_email": "Go back to the previous email",
         "toolbar_button": "Press a toolbar button such as delete, reply, forward, archive, spam, search or new mail",
         "none": "Not a mail action"}

def one(state, instr, cr):
    a, t = call(state, {"q": {"type": "choice", "instructions": instr, "criteria": cr}})
    return a["q"]["choice"], a["q"]["confidence"], t

if __name__ == "__main__":
    call("warm", {"x": {"type": "noul", "instructions": "warm"}})
    rows, ms = [], []
    for inbox, opened, cmd, want in CASES:
        names = INBOXES[inbox]
        ctx = f"A mail app. {'Email ' + str(opened) + ' is open.' if opened else 'No email is open.'} User said: {cmd}"
        kind, c1, t1 = one(ctx, "What does the user want to do?", KINDS)
        t2 = 0
        if kind == "open_email":
            cr = {f"item{i+1}": f"Email number {i+1}: {n}" for i, n in enumerate(names)}
            got, c2, t2 = one(f"User said: {cmd}", "Which email does the user mean?", cr)
        elif kind in ("next_email", "previous_email"):
            idx = (opened or 1) + (1 if kind == "next_email" else -1)
            got = f"item{min(max(idx,1),len(names))}"
        elif kind == "toolbar_button":
            got, c2, t2 = one(f"User said: {cmd}", "Which button does the user mean?", {b: f"Button: {b}" for b in TOOLBAR})
        else: got = "none"
        rows.append((cmd, want, got)); ms.append(t1 + t2)
        print(f"{'OK  ' if got == want else 'FAIL'} {t1+t2:6.1f}ms kind={kind:14s} {cmd!r}: want={want} got={got}")
    groups = {"open item": rows[:18], "next/previous": rows[18:24], "toolbar": rows[24:34], "not possible": rows[34:]}
    for g, rs in groups.items(): print(f"  {g}: {sum(r[1]==r[2] for r in rs)}/{len(rs)}")
    ok = sum(r[1] == r[2] for r in rows)
    print(f"accuracy {ok}/{len(rows)} = {ok/len(rows):.0%}; latency median {statistics.median(ms):.0f} ms, max {max(ms):.0f} ms")
