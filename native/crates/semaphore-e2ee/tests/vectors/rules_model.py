#!/usr/bin/env python3
"""A second implementation of the rules of encrypted chats (version 2), written from the design
with the Python standard library, and held to the same cases as the crate: `rules.json`.

    rules_model.py --check [dir]
                             replay every case of rules.json and every written run of runs/ (or
                             of `dir`); exit 1 on a difference
    rules_model.py --write   replay the steps of every case and write what they give

The state is the plain object the crate saves, so a case compares it whole. There is no saving,
no key and no plan object here: a plan is what the gate answers.
"""

import copy
import hashlib
import json
import pathlib
import sys

HERE = pathlib.Path(__file__).resolve().parent
FILE = HERE / "rules.json"

MAX = 2**53 - 1
STATE_VERSION = 3
CAP_LISTS = 16
# Heads kept per person: named and not reached, and contradicted.
CAP_HEADS = 16
# Entries in all lists of one person that are not gone by.
CAP_OLDER_ENTRIES = 4096
CAP_RECORDS = 1000
CAP_BAD = 1000
CAP_REMOVING = 1024
CAP_ADDING = 10
CAP_REFUSED = 20
BAD_SEAL_TRIES = 3
KEY_USES = 5000
KEY_SECONDS = 30 * 86400
ROUNDS = 3
GRACE = 300
DAY = 86400
MAX_APPS = 10
MAX_ENTRIES = 1024
MAX_GENERATION = 2**32 - 1

# The order in which tasks are done.
RANK = [
    "remove_self", "delete_keys", "end_session", "delete_state", "new_keys", "start_list",
    "register", "fetch_note", "hand_back_list", "hand_back_entries", "fetch_lists",
    "remove_entry", "hand_back_records", "fetch_records", "sign_record", "add_entry",
    "write_note", "seal_history", "delete_own_seal", "tell",
]
LEAVING = ("remove_self", "delete_keys", "end_session", "delete_state")


class Damaged(Exception):
    pass


class TooNew(Exception):
    pass


# ---- lists

def head_of(lst):
    entries = lst["entries"]
    return {"generation": lst["generation"], "number": len(entries),
            "hash": entries[-1]["hash"] if entries else ""}


def contains(lst, h):
    return (lst["generation"] == h["generation"] and 0 < h["number"] <= len(lst["entries"])
            and lst["entries"][h["number"] - 1]["hash"] == h["hash"])


def after(a, b):
    return (a["generation"], a["number"]) > (b["generation"], b["number"])


def active_at(lst, number):
    found = {}
    for entry in lst["entries"][:number]:
        if entry["kind"] == "remove":
            found.pop(entry["device"], None)
        else:
            found[entry["device"]] = entry
    return {d: found[d] for d in sorted(found)}


def active(lst):
    return active_at(lst, len(lst["entries"]))


def names(lst, device):
    return any(e["device"] == device for e in lst["entries"])


def app_active(lst, device):
    entry = active(lst).get(device)
    return entry is not None and entry["role"] == "app"


def newest(person):
    return person["lists"][-1] if person["lists"] else None


def claimed(person):
    """Something is claimed: a head named and not reached, or more of them than are kept."""
    return bool(person["claims"] or person["claims_over"])


def knows(person, h):
    return any(contains(lst, h) for lst in person["lists"])


def point(record):
    return {"number": record["number"], "hash": record["hash"]}


def generation(highest, now, clock):
    """None when there is no next generation."""
    time = clock if now > clock + DAY else now
    if highest >= MAX_GENERATION:
        return None
    return max(highest + 1, min(time, MAX_GENERATION))


# ---- the state

def new_person():
    return {"lists": [], "restarts": 0, "claims": [], "claims_over": False,
            "contradicted": [],
            "wanted": [], "offered": None, "too_new": False, "met": 0}


def new_chat(with_):
    return {"with": with_, "records": [], "named": None, "was_on": False, "let_go": False,
            "rest": None, "turning": None}


def new_state(user="me", device="d1", seal=None):
    return {
        "v": STATE_VERSION, "saves": 0, "next_task": 1, "contacts": 0,
        "own": {"user": user, "device": device, "seal": seal or "s-" + device,
                "status": "unstarted", "unreadable": False, "awaits_note": False, "left_out": 0,
                "starting": None, "removing": [], "adding": {}, "refused": [], "bad_seals": {}},
        "people": {}, "chats": {}, "outbox": {}, "keys": {}, "todo": [],
    }


SHAPE = {
    "state": ["v", "saves", "next_task", "contacts", "own", "people", "chats", "outbox", "keys", "todo"],
    "own": ["user", "device", "seal", "status", "unreadable", "awaits_note", "left_out",
            "starting", "removing", "adding", "refused", "bad_seals"],
    "person": ["lists", "restarts", "claims", "claims_over", "contradicted", "wanted",
               "offered",
               "too_new", "met"],
    "claim": ["head", "by"],
    "removing": ["device", "generation"],
    "chat": ["with", "records", "named", "was_on", "let_go", "rest", "turning"],
    "draft": ["chat", "encrypted", "seen", "rounds"],
    "key": ["key", "record", "heads", "uses", "made_at", "stale"],
    "record": ["number", "hash", "kind", "user", "device", "generation", "bytes"],
    "list": ["generation", "entries"],
    "entry": ["hash", "kind", "role", "device", "seal", "by"],
}


def load(value):
    """A saved state, or Damaged or TooNew. Unknown fields are dropped."""
    if not isinstance(value, dict):
        raise Damaged
    v = value.get("v")
    if type(v) is int and v > STATE_VERSION:
        raise TooNew
    if v not in (STATE_VERSION, STATE_VERSION - 1):
        raise Damaged

    def numbers(x):
        if isinstance(x, dict):
            for y in x.values():
                numbers(y)
        elif isinstance(x, list):
            for y in x:
                numbers(y)
        elif isinstance(x, (int, float)) and not isinstance(x, bool):
            if not isinstance(x, int) or not 0 <= x <= MAX:
                raise Damaged

    def shape(x, kind):
        if not isinstance(x, dict) or any(k not in x for k in SHAPE[kind]):
            raise Damaged
        return {k: x[k] for k in SHAPE[kind]}

    numbers(value)
    if v != STATE_VERSION:
        value = upgrade(value)
    s = shape(value, "state")
    # A state without it remembers no No.
    if isinstance(s["own"], dict):
        s["own"] = {"refused": [], **s["own"]}
    s["own"] = shape(s["own"], "own")
    s["own"]["removing"] = [shape(r, "removing") for r in s["own"]["removing"]]
    s["people"] = {u: shape(p, "person") for u, p in s["people"].items()}
    for p in s["people"].values():
        p["lists"] = [shape(lst, "list") for lst in p["lists"]]
        p["claims"] = [shape(c, "claim") for c in p["claims"]]
        p["contradicted"] = [shape(c, "claim") for c in p["contradicted"]]
        for lst in p["lists"]:
            lst["entries"] = [shape(e, "entry") for e in lst["entries"]]
    s["chats"] = {c: shape(x, "chat") for c, x in s["chats"].items()}
    for c in s["chats"].values():
        c["records"] = [shape(r, "record") for r in c["records"]]
    s["outbox"] = {m: shape(x, "draft") for m, x in s["outbox"].items()}
    s["keys"] = {c: shape(x, "key") for c, x in s["keys"].items()}
    return s


def upgrade(value):
    """A state of the version before, with the fields it has no trace of."""
    out = {**value, "v": STATE_VERSION, "contacts": 0}
    if isinstance(out.get("own"), dict):
        out["own"] = {**out["own"], "left_out": 0}
    if isinstance(out.get("people"), dict):
        out["people"] = {u: {**p, "met": 0} if isinstance(p, dict) else p
                         for u, p in out["people"].items()}
    return out


class Rules:
    """The rules over one saved state."""

    def __init__(self, state=None, **own):
        self.s = state if state is not None else new_state(**own)

    # ---- helpers
    @property
    def own(self):
        return self.s["own"]

    def person(self, user):
        return self.s["people"].setdefault(user, new_person())

    def meet(self, user):
        """There is contact with `user` now: they come first in the order of contact."""
        p = self.person(user)
        if p["met"] and p["met"] == self.s["contacts"]:
            return
        self.s["contacts"] = min(self.s["contacts"] + 1, MAX)
        p["met"] = self.s["contacts"]

    def chat(self, chat, with_):
        c = self.s["chats"].setdefault(chat, new_chat(with_))
        # The note may name a chat before anything says who the other person is.
        c["with"] = c["with"] or with_
        return c

    def task(self, kind, **fields):
        do = {"type": kind, **fields}
        if any(t["do"] == do for t in self.s["todo"]):
            return
        self.s["todo"].append({"id": self.s["next_task"], "do": do})
        self.s["next_task"] = min(self.s["next_task"] + 1, MAX)

    def drop(self, f):
        self.s["todo"] = [t for t in self.s["todo"] if not f(t["do"])]

    def tell(self, what, **fields):
        self.task("tell", what={"type": what, **fields})

    def mine(self):
        return newest(self.person(self.own["user"]))

    def claimed_me(self):
        p = self.s["people"].get(self.own["user"])
        return bool(p and claimed(p))

    def readable_keys(self):
        return self.own["status"] == "listed" and not self.own["unreadable"]

    def vouches(self):
        return self.readable_keys() and not self.claimed_me()

    def removing_from(self, device, generation_):
        """Being removed from the list of that generation."""
        return {"device": device, "generation": generation_} in self.own["removing"]

    def is_removing(self, device):
        lst = self.mine()
        return bool(lst) and self.removing_from(device, lst["generation"])

    def removing_active(self):
        """Those being removed that are still on the list gone by."""
        lst = self.mine()
        live = active(lst) if lst else {}
        return [r["device"] for r in self.own["removing"]
                if self.is_removing(r["device"]) and r["device"] in live]

    def finishing(self, c):
        """A device that waits for a yes or for its note, or whose note did not fit every chat,
        and knows nothing about this chat."""
        unsure = (self.own["awaits_note"] or self.own["status"] == "waiting"
                  or self.own["left_out"] > 0
                  # Read without making an entry: asking changes nothing.
                  or self.own["status"] == "unstarted"
                  and bool(self.s["people"].get(self.own["user"], {}).get("lists")))
        return bool(unsure and not c["was_on"] and not c["let_go"])

    # ---- what is computed
    def counts(self, record):
        if record["kind"] == "on":
            return True
        if record["kind"] != "off":
            return False
        p = self.s["people"].get(record["user"])
        lst = p and newest(p)
        return bool(lst and lst["generation"] == record["generation"]
                    and app_active(lst, record["device"]) and not claimed(p)
                    and (record["user"] != self.own["user"] or self.own["status"] == "listed"))

    def mode_of(self, c):
        if c["let_go"] or not c["was_on"]:
            return {"type": "readable"}
        if c["named"] or c["rest"]:
            return {"type": "encrypted"}
        for r in reversed(c["records"]):
            if self.counts(r):
                if r["kind"] == "on":
                    return {"type": "encrypted"}
                return {"type": "asked", "user": r["user"], "device": r["device"]}
        return {"type": "encrypted"}

    def readable(self, c):
        return self.mode_of(c)["type"] == "readable"

    def turning_on(self, c):
        return bool(c["turning"] and c["turning"]["on"])

    # ---- goals make tasks
    def refusals(self):
        """The devices this person said no to, against my list: after every event."""
        own = self.own
        person = self.s["people"].get(own["user"])
        lst = person and newest(person)
        if not lst:
            return
        live = active(lst)
        apps = [d for d in own["refused"] if app_active(lst, d)]
        own["refused"] = [d for d in own["refused"] if d in live or not names(lst, d)]
        if not self.readable_keys():
            return
        for d in apps:
            # Once: one that is being removed already changes nothing.
            self.ev_tap_remove(d)

    def goals(self):
        self.refusals()
        own, todo = self.own, []
        # No note for a device that is being removed or got a No.
        self.drop(lambda a: a["type"] == "write_note"
                  and (self.is_removing(a["device"]) or a["device"] in own["refused"]))
        if self.readable_keys():
            todo += [("remove_entry", {"device": d}) for d in self.removing_active()]
            if self.vouches():
                todo += [("add_entry", {"device": d}) for d in sorted(own["adding"])]
            for cid, c in sorted(self.s["chats"].items()):
                t = c["turning"]
                if t and not c["rest"]:
                    todo.append(("sign_record", {"chat": cid, "on": t["on"], "after": t["after"]}))
        if (own["starting"] is not None and own["status"] == "unstarted"
                and not any(t["do"]["type"] == "new_keys" for t in self.s["todo"])):
            todo.append(("start_list", {"generation": own["starting"], "proof": True}))
        wanted = [{"type": k, **f} for k, f in todo]
        kinds = ("remove_entry", "add_entry", "sign_record")
        self.drop(lambda a: (a["type"] in kinds or a["type"] == "start_list" and a["proof"])
                  and a not in wanted)
        for k, f in todo:
            self.task(k, **f)
        self.s["todo"].sort(key=lambda t: (RANK.index(t["do"]["type"]), t["id"]))
        if own["status"] == "removed":
            self.drop(lambda a: a["type"] not in LEAVING)

    def apply(self, event):
        fields = {k: v for k, v in event.items() if k not in ("type", "tasks")}
        if event["type"] in ("tap_turn", "tap_cancel_turn", "tap_write_readable", "write") and (
                self.s["chats"].get(event["chat"], {}).get("with") or event["with"]) != event["with"]:
            answer = {"type": "other_person"}
        else:
            answer = getattr(self, "ev_" + event["type"])(**fields)
        self.goals()
        return answer or {"type": "none"}

    # ---- 2.4: lists
    def ev_lists(self, user, lists, now, clock):
        p, mine, own = self.person(user), user == self.own["user"], self.own
        own_starting = own["starting"]
        before = newest(p)
        before = copy.deepcopy(before)
        self.drop(lambda a: a["type"] == "fetch_lists" and a["user"] == user)
        server = sorted((copy.deepcopy(x) for x in lists if x["entries"]),
                        key=lambda x: x["generation"])
        over, accepted = False, len(p["lists"])
        held, own_start = list(p["lists"]), False
        if server:
            p["too_new"] = False
        if not server:
            if p["lists"]:
                p["offered"] = {"generation": 0, "entries": []}
        elif not p["lists"]:
            p["lists"] = list(server)
            self.trim(p)
        else:
            top, known = server[-1], newest(p)
            p["offered"] = None
            started = next((x for x in server if mine and x["generation"] == own["starting"]
                            and x["entries"][0]["device"] == own["device"]), None)
            if started:
                self.replace(p, started)
                over, own_start = True, True
                server = [x for x in server if x != started] + [started]
            elif top["generation"] < known["generation"]:
                if mine and own["status"] in ("unstarted", "waiting") and own["starting"] is None:
                    self.replace(p, top)
                    over = True
                else:
                    p["offered"] = top
            elif top["generation"] == known["generation"] and contains(top, head_of(known)):
                p["lists"][-1] = top
            elif contains(known, head_of(top)):
                pass
            else:
                self.replace(p, top)
                over = True
            rest = server if p["offered"] else [x for x in server if x != newest(p)]
            for lst in rest:
                hit = [i for i, o in enumerate(p["lists"][:-1]) if contains(lst, head_of(o))]
                if hit:
                    p["lists"][hit[0]] = lst
                elif any(contains(lst, h) for h in p["wanted"]) and not knows(p, head_of(lst)):
                    p["lists"].insert(len(p["lists"]) - 1, lst)
            self.trim(p)
        new = newest(p)
        # A start-over of this device that the server shows ends the doubt about the lists before
        # it, and the removals from them: not the tap, which may be canceled. After a cancel a
        # list that begins with this device can be an old one, shown again: nothing ends.
        started_anew = bool(
            mine and new and new["entries"][0]["device"] == own["device"]
            and new["generation"] == own_starting)
        if started_anew:
            p["claims"] = [c for c in p["claims"]
                           if c["head"]["generation"] > new["generation"]]
            p["claims_over"] = False
            own["removing"] = []
            # A No ends with this device's own start-over too. One from elsewhere leaves it.
            own["refused"] = [d for d in own["refused"] if names(new, d)]
        # Two branches of one generation are doubt, whoever's list it is.
        if over and not own_start and any(
                old["generation"] == new["generation"]
                and not contains(new, head_of(old)) and not contains(old, head_of(new))
                for old in held):
            p["claims_over"] = True
        started_over = (not mine and over
                        and new["generation"] != (before["generation"] if before else None))
        contradicted, older = self.settle(p, mine)
        if mine and server:
            self.drop(lambda a: a["type"] == "start_list" and not a["proof"])
        self.hand_back(user, p, server)
        for claim in contradicted:
            self.contradict(user, claim["head"], claim["by"])
        if started_over:
            # A new generation always has its line.
            self.line(user)
        elif older and before is None:
            self.older_named(user)
        if before != newest(p) or len(p["lists"]) != accepted:
            for cid, c in sorted(self.s["chats"].items()):
                if c["rest"] and user in (own["user"], c["with"]):
                    self.task("fetch_records", chat=cid)
        if mine:
            self.stand(before, held, over, not server, now, clock)

    def hand_back(self, user, p, server):
        mine, own = user == self.own["user"], self.own
        by_generation = {x["generation"]: x for x in server}
        top = max(by_generation, default=0)
        tasks = []
        for lst in p["lists"]:
            theirs = by_generation.get(lst["generation"])
            if theirs is None:
                above = lst["generation"] > top
                if mine and own["status"] == "listed" and names(lst, own["device"]):
                    tasks.append(("hand_back_list",
                                  {"head": head_of(lst), "proof": bool(server) and above}))
            elif contains(lst, head_of(theirs)) and len(theirs["entries"]) < len(lst["entries"]):
                tasks.append(("hand_back_entries",
                              {"user": user, "head": head_of(lst), "from": len(theirs["entries"])}))
        wanted = [{"type": k, **f} for k, f in tasks]
        self.drop(lambda a: (a["type"] == "hand_back_entries" and a["user"] == user
                             or a["type"] == "hand_back_list" and mine) and a not in wanted)
        for k, f in tasks:
            self.task(k, **f)

    def ev_bad_list(self, user, too_new):
        self.person(user)["too_new"] = too_new
        self.drop(lambda a: a == {"type": "fetch_lists", "user": user})

    def trim(self, p):
        p["lists"] = p["lists"][-CAP_LISTS:]
        while (len(p["lists"]) > 1
               and sum(len(x["entries"]) for x in p["lists"][:-1]) > CAP_OLDER_ENTRIES):
            p["lists"].pop(0)

    def replace(self, p, lst):
        """Take `lst` as the newest, or the longer list of it that is already accepted."""
        lst = next((o for o in p["lists"] if contains(o, head_of(lst))), lst)
        p["lists"] = [o for o in p["lists"] if not contains(lst, head_of(o))] + [lst]
        p["restarts"] = min(p["restarts"] + 1, MAX)
        self.trim(p)

    def settle(self, p, mine):
        """For each claimed head: on the newest list it is done; known elsewhere, or not after the
        newest head, it is contradicted (given back); else it stays. One of a later generation
        than the list gone by stays claimed. A friend's of an earlier one is no doubt: they
        started over since, and it is dropped."""
        lst = newest(p)
        kept, contradicted, older = [], [], False
        for claim in p["claims"]:
            h = claim["head"]
            if lst and contains(lst, h):
                continue
            if lst and h["generation"] < lst["generation"] and not mine:
                older = True
                continue
            later = bool(lst) and h["generation"] > lst["generation"]
            passed = bool(lst) and not after(h, head_of(lst))
            (contradicted if not later and (knows(p, h) or passed) else kept).append(claim)
        p["claims"] = kept
        return contradicted, older

    def heard(self, user, h, by):
        """Somebody named this head."""
        p = self.person(user)
        lst = newest(p)
        if lst and (contains(lst, h) or lst["generation"] > h["generation"]):
            return
        if not lst or after(h, head_of(lst)):
            self.claim(user, h, by)
        elif not self.contradict(user, h, by):
            return
        self.task("fetch_lists", user=user)

    def claim(self, user, h, by):
        """Claimed heads are kept; one more than there is room for is not, and counts as a claim
        that no list can settle."""
        p, me = self.person(user), self.own["user"]
        for c in p["claims"]:
            if c["head"] == h:
                if by == me:
                    c["by"] = me
                return
        if len(p["claims"]) >= CAP_HEADS:
            p["claims_over"] = True
            return
        p["claims"].append({"head": dict(h), "by": by})

    def contradict(self, user, h, by):
        """A named head the list here contradicts. The same head counts once (for my own list, a
        word of my own still counts after a friend's)."""
        p, me = self.person(user), self.own["user"]
        mine, by_me = user == me, by == me
        for c in p["contradicted"]:
            if c["head"] == h and (not mine or c["by"] == me or not by_me):
                return False
        p["contradicted"] = (p["contradicted"] + [{"head": dict(h), "by": by}])[-CAP_HEADS:]
        p["restarts"] = min(p["restarts"] + 1, MAX)
        # Another branch: doubt, which only the button ends.
        p["claims_over"] = True
        if mine and by_me:
            if self.own["status"] == "listed":
                self.stop()
        elif mine:
            self.tell("own_devices_questioned", by=by)
        return True

    def older_named(self, user):
        """A friend's list of an earlier generation than the one gone by was named."""
        p = self.person(user)
        p["restarts"] = min(p["restarts"] + 1, MAX)
        self.line(user)

    def line(self, user):
        self.tell("started_over", user=user, count=self.person(user)["restarts"])

    # ---- where my own list leaves this device
    def stand(self, before, held, over, none, now, clock):
        own, lst = self.own, self.mine()
        me = own["device"]
        taken = copy.deepcopy(own["removing"])
        if lst:
            live = active(lst)
            generation_ = lst["generation"]

            def being_removed(d):
                if (d in live and d != me and not self.removing_from(d, generation_)
                        and len(own["removing"]) < CAP_REMOVING):
                    own["removing"].append({"device": d, "generation": generation_})

            # What a device being removed let in, new here: on no list accepted before.
            old = [e["hash"] for o in held for e in o["entries"]]
            for x in lst["entries"]:
                if x["kind"] == "add" and x["hash"] not in old and self.is_removing(x["by"]):
                    being_removed(x["device"])
            # A removal on another branch of the same list, if its signer could sign it here.
            gone = [x["device"]
                    for o in self.person(own["user"])["lists"][:-1]
                    # Judged once: when it is shown, or given up for this one.
                    if o["generation"] == generation_ and (o == before or o not in held)
                    for x in o["entries"]
                    if x["kind"] == "remove" and x["by"] in live and not self.is_removing(x["by"])]
            # A device that is still to be let in leaves that to the others.
            for d in gone if own["status"] not in ("unstarted", "waiting") else []:
                being_removed(d)
            own["removing"] = [r for r in own["removing"]
                               if r["generation"] != generation_ or not names(lst, r["device"])
                               or r["device"] in live]
        entry = active(lst).get(me) if lst else None
        act = entry is not None and entry["seal"] == own["seal"]
        removed = lst is not None and entry is None and names(lst, me)
        status = own["status"]
        if status == "unstarted":
            # Keys that are to be deleted are not listed again, whatever is shown next.
            if any(t["do"] == {"type": "new_keys", "keep_old": False} for t in self.s["todo"]):
                return
            if own["starting"] is not None and lst and lst["generation"] >= own["starting"]:
                own["starting"] = None
                if act and lst["entries"][0]["device"] == me:
                    own["status"] = "listed"
                else:
                    self.stop()
            if own["status"] == "unstarted" and own["starting"] is None:
                if removed:
                    self.task("new_keys", keep_old=False)
                elif none and lst is None:
                    self.task("register", identity=None)
                    if not any(t["do"]["type"] == "start_list" and not t["do"]["proof"]
                               for t in self.s["todo"]):
                        self.task("start_list", generation=generation(0, now, clock),
                                  proof=False)
                elif act:
                    own["status"] = "listed"
                elif lst:
                    own["status"] = "waiting"
                    self.task("register", identity=lst["entries"][0]["hash"])
        elif status == "waiting":
            if act:
                own["status"] = "listed"
                by = next((x["role"] for x in lst["entries"] if x["device"] == entry["by"]), "app")
                if by == "app" and entry["by"] != me:
                    own["awaits_note"] = True
                    self.task("fetch_note")
                elif entry["by"] != me:
                    self.leave_unknown()
                self.drop(lambda a: a["type"] == "register")
            elif removed:
                self.leave_unknown()
                own["status"] = "unstarted"
                self.task("new_keys", keep_old=False)
            elif lst:
                self.drop(lambda a: a["type"] == "register")
                self.task("register", identity=lst["entries"][0]["hash"])
        elif status == "listed":
            by = [x["by"] for x in lst["entries"] if x["device"] == me] if removed else []
            if over:
                self.stop()
            elif removed and {"device": by[-1], "generation": lst["generation"]} in taken:
                # Said by a device this person is removing: stop, and keep the keys.
                p = self.person(own["user"])
                p["restarts"] = min(p["restarts"] + 1, MAX)
                p["claims_over"] = True
                self.stop()
            elif removed:
                self.leave(False)
            else:
                if own["awaits_note"]:
                    self.task("fetch_note")
                if before and before["generation"] == lst["generation"]:
                    start = len(before["entries"])
                    for x in lst["entries"][start:]:
                        d = x["device"]
                        if x["kind"] == "add" and x["by"] == me and d in active(lst):
                            if x["role"] == "app":
                                if not own["awaits_note"]:
                                    self.task("write_note", device=d)
                                if own["adding"].get(d):
                                    self.task("seal_history", device=d)
                            else:
                                self.task("seal_history", device=d)
                        elif x["kind"] == "add" and d != me and d in active(lst):
                            self.tell("device_added", device=d, by=x["by"])
                live = active(lst)
                own["adding"] = {d: h for d, h in own["adding"].items() if not names(lst, d)}
                self.drop(lambda a: a["type"] in ("seal_history", "write_note")
                          and a["device"] not in live)

    def stop(self):
        self.own["status"] = "stopped"
        self.own["adding"] = {}
        # New keys asked for before this was seen are no answer to it.
        self.drop(lambda a: a["type"] in ("seal_history", "write_note")
                  or a == {"type": "new_keys", "keep_old": True})
        self.drop_pending_off()

    def drop_pending_off(self):
        for c in self.s["chats"].values():
            if c["turning"] and not c["turning"]["on"]:
                c["turning"] = None

    def leave(self, tell_server):
        self.own["status"] = "removed"
        self.s["todo"] = []
        if tell_server:
            self.task("remove_self")
        self.task("delete_keys")
        self.task("end_session", device=self.own["device"])
        self.task("delete_state")

    # ---- 2.5: headers and the note
    def ev_header(self, chat, user, device, heads, record, **other):
        with_ = other["with"]
        p = self.s["people"].get(user)
        if not p or not any(names(x, device) for x in p["lists"]) or record["number"] == 0:
            return
        if user != self.own["user"]:
            self.meet(user)
        own_head = heads[user]
        gone_by = newest(p)
        # A device left behind counts for its record, not for heads.
        current = bool(gone_by) and (app_active(gone_by, device) or any(
            x["generation"] > gone_by["generation"] and app_active(x, device) for x in p["lists"]))
        lst = next((x for x in p["lists"] if contains(x, own_head)), None)
        if lst is None:
            # The record is taken before the writer's head can end this.
            self.named_record(chat, self.chat(chat, with_), record)
            if current:
                self.heard(user, own_head, user)
            return
        entry = active_at(lst, own_head["number"]).get(device)
        if not entry or entry["role"] != "app":
            return
        c = self.chat(chat, with_)
        self.named_record(chat, c, record)
        for other_user in sorted(heads):
            if current:
                self.heard(other_user, heads[other_user], user)

    def named_record(self, cid, c, record):
        """A header or the note named a record."""
        n = record["number"]
        if 0 < n <= len(c["records"]) and c["records"][n - 1]["hash"] == record["hash"]:
            return
        c["was_on"], c["let_go"] = True, False
        if n > len(c["records"]) and (c["named"] is None or n > c["named"]["number"]):
            c["named"] = {"number": n, "hash": record["hash"]}
        self.task("fetch_records", chat=cid)

    def note(self):
        def order(user):
            return -self.s["people"].get(user, {}).get("met", 0)

        chats, left_out = [], self.own["left_out"]
        for cid, c in sorted(self.s["chats"].items(), key=lambda x: (order(x[1]["with"]), x[0])):
            points = ([point(c["records"][-1])] if c["records"] else [])
            points += [c["named"]] if c["named"] else []
            if points:
                chats.append([cid, c["with"], max(points, key=lambda r: r["number"])])
            elif self.mode_of(c)["type"] != "readable":
                left_out = min(left_out + 1, MAX)
        people = []
        for user, p in sorted(self.s["people"].items(), key=lambda x: (order(x[0]), x[0])):
            if p["lists"]:
                claimed = max((c["head"] for c in p["claims"]),
                              key=lambda h: (h["generation"], h["number"]), default=None)
                others = p["lists"] if claimed else p["lists"][:-1]
                people.append([user, claimed or head_of(p["lists"][-1]),
                               [head_of(x) for x in others]])
        return {"chats": chats, "people": people, "left_out": left_out}

    def leave_unknown(self):
        self.own["left_out"] = max(self.own["left_out"], 1)

    def let_in(self):
        me, lst = self.own["device"], self.mine()
        return [d for d, e in (active(lst) if lst else {}).items()
                if e["by"] == me and e["role"] == "app"]

    def note_owed(self):
        return bool(self.own["status"] == "listed" and self.own["awaits_note"] and self.let_in())

    def ev_note(self, chats, people, left_out):
        if not self.own["awaits_note"]:
            return
        self.own["awaits_note"], self.own["left_out"] = False, left_out
        self.drop(lambda a: a["type"] == "fetch_note")
        if self.own["status"] == "listed":
            for device in self.let_in():
                self.task("write_note", device=device)
        for cid, with_, record in chats:
            if record["number"] != 0:
                self.named_record(cid, self.chat(cid, with_), record)
        for user, top, older in people:
            if user == self.own["user"]:
                continue
            p = self.person(user)
            p["wanted"] = (p["wanted"] + older)[-CAP_LISTS:]
            lst = newest(p)
            if lst and contains(lst, top):
                continue
            if lst and not after(top, head_of(lst)):
                p["wanted"] = (p["wanted"] + [top])[-CAP_LISTS:]
                if top["generation"] < lst["generation"]:
                    self.older_named(user)
                else:
                    self.contradict(user, top, self.own["user"])
            else:
                self.claim(user, top, self.own["user"])
            self.task("fetch_lists", user=user)

    # ---- 2.6: a chat
    def ev_records(self, chat, chain, rest, **other):
        c = self.chat(chat, other["with"])
        chain = copy.deepcopy(chain)
        self.drop(lambda a: a.get("chat") == chat and (
            a["type"] == "fetch_records"
            or a["type"] == "hand_back_records" and a["from"] != len(chain)))
        if any(r["number"] != i for i, r in enumerate(chain, 1)) or len(chain) > CAP_RECORDS:
            chain, rest = [], "unchecked"
        n = len(c["records"])
        fork = any(a["hash"] != b["hash"] for a, b in zip(c["records"], chain))
        short = len(chain) < n
        if fork or (short and rest):
            if not rest:
                c["records"] = copy.deepcopy(chain)
                self.tell("settings_changed", chat=chat)
                c["rest"] = None
            else:
                c["rest"] = rest
            c["was_on"], c["let_go"] = True, False
        else:
            for r in chain[n:]:
                c["records"].append(copy.deepcopy(r))
                if r["kind"] == "on":
                    c["was_on"], c["let_go"] = True, False
            c["rest"] = rest
            if rest:
                c["was_on"], c["let_go"] = True, False
            if short and not (c["turning"] and c["turning"]["instead"]):
                self.task("hand_back_records", chat=chat, **{"from": len(chain)})
            else:
                self.drop(lambda a: a["type"] == "hand_back_records" and a["chat"] == chat)
        if c["named"] and c["named"]["number"] <= len(c["records"]):
            c["named"] = None
        self.pending_turn(chat, c, chain, rest)

    def pending_turn(self, cid, c, chain, rest):
        """Judged on the server's chain, not on the one kept."""
        t = c["turning"]
        if not t:
            return
        on, aft, instead = t["on"], t["after"], t["instead"]
        at = aft["number"] if aft else 0
        last = next((r["kind"] for r in reversed(chain) if r["kind"] in ("on", "off")), None)
        end = point(chain[-1]) if chain else None
        if len(chain) < at:
            if instead and not rest:
                c["turning"] = {"on": True, "after": end, "instead": True}
            return
        if at and chain[at - 1]["hash"] != aft["hash"]:
            if on:
                if last == "on" and not rest:
                    self.turned_on(c)
                else:
                    c["turning"] = {"on": True, "after": end, "instead": instead}
            else:
                c["turning"] = None
                self.tell("could_not_turn_off", chat=cid)
            return
        if len(chain) == at:
            return
        r = chain[at]
        mine = (r["user"] == self.own["user"] and r["device"] == self.own["device"]
                and r["kind"] == "off")
        if on:
            if last == "on":
                self.turned_on(c)
            elif not rest:
                c["turning"] = {"on": True, "after": end, "instead": instead}
        else:
            c["turning"] = None
            if mine and not rest and not any(x["kind"] == "on" for x in chain[at:]):
                c["let_go"], c["named"] = True, None
            elif self.mode_of(c)["type"] == "encrypted":
                self.tell("could_not_turn_off", chat=cid)

    def turned_on(self, c):
        """A "turn on" that is done is on, also when the chain kept here is not the server's."""
        c["turning"], c["was_on"], c["let_go"] = None, True, False

    def ev_tap_turn(self, chat, on, **other):
        c = self.chat(chat, other["with"])
        # "Turn it on" is kept in every state; "Turn off" needs a listed device.
        if on or self.readable_keys() and self.mode_of(c)["type"] == "encrypted":
            c["turning"] = {"on": on, "after": point(c["records"][-1]) if c["records"] else None,
                            "instead": False}

    def ev_tap_cancel_turn(self, chat, **other):
        self.chat(chat, other["with"])["turning"] = None

    def ev_tap_write_readable(self, chat, record, **other):
        c = self.chat(chat, other["with"])
        asked = self.mode_of(c)["type"] == "asked"
        answers = (self.finishing(c) if record is None
                   else asked and point(c["records"][-1]) == record)
        if answers and not self.turning_on(c):
            c["let_go"], c["turning"] = True, None
            return
        self.task("fetch_records", chat=chat)
        return {"type": "stale"}

    # ---- task results
    def ev_did(self, id):
        self.s["todo"] = [t for t in self.s["todo"] if t["id"] != id]

    def ev_failed(self, id, why):
        t = next((t["do"] for t in self.s["todo"] if t["id"] == id), None)
        if not t:
            return
        self.ev_did(id)
        if t["type"] == "add_entry":
            self.own["adding"].pop(t["device"], None)
        if t["type"] == "sign_record":
            self.s["chats"][t["chat"]]["turning"] = None
            if t["on"]:
                self.tell("could_not_turn_on", chat=t["chat"], why=why)
            else:
                self.tell("could_not_turn_off", chat=t["chat"])
        if t["type"] == "hand_back_records" and why == "signer_unknown" and self.readable_keys():
            c, k = self.s["chats"][t["chat"]], t["from"]
            if k <= len(c["records"]):
                c["turning"] = {"on": True, "after": point(c["records"][k - 1]) if k else None,
                                "instead": True}

    # ---- 2.7: own device, taps, leaving
    def ev_keys(self, device, seal):
        own = self.own
        # Keys that nothing asked for any more don't end a stop.
        asked = any(t["do"]["type"] == "new_keys" for t in self.s["todo"])
        if own["status"] != "stopped" or asked:
            own["status"] = "unstarted"
        own["device"], own["seal"] = device, seal
        if own["awaits_note"]:
            self.leave_unknown()
        own["awaits_note"], own["adding"] = False, {}
        own["bad_seals"] = {}
        self.s["keys"] = {}
        self.drop(lambda a: a["type"] in ("new_keys", "register", "fetch_note", "start_list"))
        self.task("fetch_lists", user=own["user"])
        self.drop_pending_off()

    def ev_keys_readable(self, readable):
        self.own["unreadable"] = not readable

    def room(self, lst):
        live = active(lst)
        if len(lst["entries"]) + 1 + len(live) + 1 > MAX_ENTRIES:
            return "list_full"
        if (sum(e["role"] == "app" for e in live.values()) >= MAX_APPS
                or len(self.own["adding"]) >= CAP_ADDING):
            return "pick_device_to_remove"
        return None

    def ask_about(self, device, consent_for):
        if self.own["status"] == "listed" and self.claimed_me():
            return "doubt"
        lst = self.mine()
        if (not self.vouches() or not lst or names(lst, device)
                or consent_for != {"device": device, "identity": lst["entries"][0]["hash"]}):
            return "no"
        return "full" if self.room(lst) else "ask"

    def ev_tap_yes(self, device, consent_for, history):
        asked = self.ask_about(device, consent_for)
        if asked == "doubt":
            return {"type": "doubt"}
        if asked == "no":
            return
        if asked == "full" and device not in self.own["adding"]:
            return {"type": self.room(self.mine())}
        self.own["refused"] = [d for d in self.own["refused"] if d != device]
        self.own["adding"][device] = history

    def ev_tap_no(self, device):
        if device != self.own["device"]:
            self.own["adding"].pop(device, None)
            kept = [d for d in self.own["refused"] if d != device] + [device]
            self.own["refused"] = kept[-CAP_REFUSED:]
            self.task("end_session", device=device)

    def ev_tap_remove(self, device):
        own, lst = self.own, self.mine()
        if device == own["device"]:
            return
        own["adding"].pop(device, None)
        if not self.readable_keys():
            self.task("end_session", device=device)
            return {"type": "session_only"}
        if lst and device in active(lst):
            if self.is_removing(device) or len(own["removing"]) >= CAP_REMOVING:
                return
            own["removing"].append({"device": device, "generation": lst["generation"]})
        self.task("end_session", device=device)

    def ev_tap_send_history(self, device):
        if self.vouches() and device in active(self.mine()):
            self.task("seal_history", device=device)

    def last_app(self):
        apps = [d for d, e in active(self.mine()).items() if e["role"] == "app"]
        return apps == [self.own["device"]]

    def ev_tap_sign_out(self):
        if self.own["status"] == "listed" and self.last_app():
            return {"type": "last_device"}
        self.leave(self.own["status"] == "listed")

    def ev_tap_sign_out_keep(self):
        # The app ends the session now; nothing is kept to do it later.
        return {"type": "sign_out"}

    def ev_tap_sign_out_delete(self):
        self.leave(self.own["status"] == "listed")

    def ev_tap_that_was_me(self):
        if self.own["status"] == "stopped":
            self.task("new_keys", keep_old=True)

    def ev_tap_start_over(self, proven, sealed, now, clock):
        if not proven:
            return {"type": "needs_proof", "warn": sealed}
        making_keys = any(t["do"]["type"] == "new_keys" for t in self.s["todo"])
        if self.own["starting"] is not None and not making_keys:
            return
        if now > clock + DAY:
            return {"type": "clock_wrong"}
        lists = self.person(self.own["user"])["lists"]
        highest = max([x["generation"] for x in lists if x["generation"] <= clock + DAY],
                      default=0)
        g = generation(highest, now, clock)
        if g is None:
            return {"type": "no_next_generation"}
        self.own["starting"] = g
        if self.own["status"] == "waiting":
            self.leave_unknown()
        self.own["status"] = "unstarted"
        self.own["adding"] = {}
        self.task("new_keys", keep_old=True)

    def ev_cancel_start_over(self):
        own = self.own
        if own["starting"] is None:
            return
        own["starting"] = None
        lst = self.mine()
        entry = active(lst).get(own["device"]) if lst else None
        # New keys not made yet are not made while the ones here are on the list.
        if entry and entry["seal"] == own["seal"]:
            self.drop(lambda a: a == {"type": "new_keys", "keep_old": True})
        self.task("fetch_lists", user=own["user"])

    def recovery_entry(self):
        lst = self.mine()
        found = [e for e in active(lst).values() if e["role"] == "recovery"] if lst else []
        return found[0]["device"] if found else None

    def ev_tap_make_recovery(self, device, native):
        if not native:
            return {"type": "recovery_needs_app"}
        lst = self.mine()
        if self.vouches() and not names(lst, device):
            return {"type": "add_recovery", "old": self.recovery_entry(), "new": device}

    def ev_recovery(self, device, consent_for):
        lst = self.mine()
        status = self.own["status"]
        entry = active(lst).get(device) if lst else None
        if (status in ("waiting", "listed") and not self.own["unreadable"] and entry
                and entry["role"] == "recovery"
                and consent_for == {"device": device, "identity": lst["entries"][0]["hash"]}):
            return {"type": "use_recovery", "add": status == "waiting"}
        return {"type": "recovery_replaced"}

    def ev_bad_seal(self, key):
        tries = self.own["bad_seals"]
        if key not in tries and len(tries) >= CAP_BAD:
            return
        tries[key] = min(tries.get(key, 0) + 1, MAX)
        if tries[key] <= BAD_SEAL_TRIES:
            self.task("delete_own_seal", key=key)

    # ---- 2.8: sending
    def seen(self, cid, with_):
        c = self.s["chats"].get(cid) or new_chat(with_)
        restarts = {u: (self.s["people"].get(u) or new_person())["restarts"]
                    for u in (self.own["user"], with_)}
        return {"encrypted": not self.readable(c) or self.turning_on(c), "restarts": restarts}

    def ev_write(self, message, chat, seen, **other):
        if message in self.s["outbox"]:
            return
        c = self.chat(chat, other["with"])
        self.meet(other["with"])
        self.s["outbox"][message] = {
            "chat": chat,
            "encrypted": seen["encrypted"] or not self.readable(c) or self.turning_on(c),
            "seen": dict(seen["restarts"]), "rounds": 0}

    def retry(self, message):
        d = self.s["outbox"].get(message)
        if d:
            d["rounds"] = 0
            for user in (self.own["user"], self.s["chats"][d["chat"]]["with"]):
                self.task("fetch_lists", user=user)
            self.task("fetch_records", chat=d["chat"])

    def ev_tap_send(self, message, seen):
        d = self.s["outbox"].get(message)
        if d:
            d["seen"] = dict(seen["restarts"])
            self.retry(message)

    def ev_tap_retry(self, message):
        self.retry(message)

    def ev_tap_use_server_devices(self, user, head, claims, claims_over, offered, message):
        p, mine = self.person(user), user == self.own["user"]
        shown = (head_of(newest(p)) if newest(p) else None,
                 [c["head"] for c in p["claims"]],
                 p["claims_over"],
                 head_of(p["offered"]) if p["offered"] else None)
        usable = claims or claims_over or not mine and offered and offered["number"] > 0
        if shown != (head, claims, claims_over, offered) or not usable:
            return {"type": "stale"}
        p["claims"], p["claims_over"] = [], False
        if mine:
            if self.own["status"] == "stopped":
                self.task("new_keys", keep_old=True)
        else:
            if p["offered"] and p["offered"]["entries"]:
                self.replace(p, p["offered"])
            else:
                p["restarts"] = min(p["restarts"] + 1, MAX)
            p["offered"] = None
            self.line(user)
        d = self.s["outbox"].get(message) if message else None
        if d:
            d["seen"][user], d["rounds"] = p["restarts"], 0

    def ev_refused(self, message, why):
        d = self.s["outbox"].get(message)
        if not d:
            return
        rounds = d["rounds"]
        self.retry(message)
        d["rounds"] = min(rounds + 1, MAX)
        if why == "stale" and d["chat"] in self.s["keys"]:
            self.s["keys"][d["chat"]]["stale"] = True
        if why == "encrypted":
            c = self.s["chats"][d["chat"]]
            c["was_on"], c["let_go"] = True, False

    def ev_done(self, message):
        self.s["outbox"].pop(message, None)

    def gate(self, message, now):
        def no(why, **more):
            return {"type": "blocked", "why": why, **more}

        d = self.s["outbox"].get(message)
        c = d and self.s["chats"].get(d["chat"])
        if not c:
            return no("no_draft")
        members = sorted((self.own["user"], c["with"]))
        tried = d["rounds"] >= ROUNDS
        if self.readable(c):
            if self.turning_on(c):
                return no("turning_on")
            if not d["encrypted"] and self.finishing(c):
                return no("finishing_setup")
            if not d["encrypted"]:
                return no("could_not_send") if tried else {"type": "send", "sealed": False}
        if self.own["unreadable"]:
            return no("no_keys")
        if self.own["status"] != "listed":
            status = self.own["status"]
            return no("waiting" if status == "unstarted" else status)
        if self.removing_active():
            return no("removing")
        people = [self.s["people"].get(u) or new_person() for u in members]
        for u, p in zip(members, people):
            if p["too_new"] or c["rest"] == "too_new":
                return no("too_new", user=u)
        for u, p in zip(members, people):
            if p["restarts"] != d["seen"].get(u, 0):
                return no("started_over", user=u)
        for u, p in zip(members, people):
            if claimed(p):
                return no("checking", user=u)
        for u, p in zip(members, people):
            if p["offered"]:
                return no("server_lost", user=u)
        if not c["records"]:
            return no("no_record")
        for u, p in zip(members, people):
            if not p["lists"]:
                return no("no_list", user=u)
        if tried:
            return no("could_not_send")
        record = point(c["records"][-1])
        heads = {u: head_of(newest(p)) for u, p in zip(members, people)}
        k = self.s["keys"].get(d["chat"])
        if (k and not k["stale"] and k["record"] == record and k["heads"] == heads
                and k["uses"] < KEY_USES and 0 <= now - k["made_at"] < KEY_SECONDS):
            use = k["key"]
        else:
            use = None
        seal_to = [[u, x] for u, p in zip(members, people) for x in active(newest(p))]
        return {"type": "send", "sealed": True, "use": use, "record": record, "heads": heads,
                "seal_to": seal_to}

    def outgoing(self, message, now):
        answer = self.gate(message, now)
        if answer.get("use"):
            chat = self.s["outbox"][message]["chat"]
            self.s["keys"][chat]["uses"] += 1
        return answer

    def key_made(self, message, now, key):
        """The key of the plan the gate gives for `message` at `now`."""
        plan = self.outgoing(message, now)
        if plan.get("sealed"):
            chat = self.s["outbox"][message]["chat"]
            self.s["keys"][chat] = {"key": key, "record": plan["record"], "heads": plan["heads"],
                                    "uses": 1, "made_at": min(now, MAX), "stale": False}

    # ---- questions
    def may_hand_over(self, head_, target):
        lst = self.mine()
        return bool(self.vouches() and lst and not self.is_removing(target)
                    and target in active(lst)
                    and (not after(head_, head_of(lst))
                         or knows(self.person(self.own["user"]), head_)))

    def may_repair(self, head_, target):
        p = self.s["people"].get(self.own["user"])
        return bool(self.may_hand_over(head_, target)
                    and any(contains(x, head_) and target in active_at(x, head_["number"])
                            for x in p["lists"]))

    def is_app_device(self, user, device):
        p = self.s["people"].get(user)
        return bool(p and p["lists"] and app_active(p["lists"][-1], device))

    def is_app_device_at(self, user, head_, device):
        p = self.s["people"].get(user)
        for x in (p["lists"] if p else []):
            if contains(x, head_):
                entry = active_at(x, head_["number"]).get(device)
                return bool(entry and entry["role"] == "app")
        return False

    def devices_offer(self, user):
        p = self.s["people"].get(user)
        if p is None:
            return None
        gone_by = newest(p)
        offered = None if p["offered"] is None else head_of(p["offered"])
        claims = [claim["head"] for claim in p["claims"]]
        if not (claims or p["claims_over"]
                or user != self.own["user"] and offered and offered["number"] > 0):
            return None
        return {"user": user, "head": head_of(gone_by) if gone_by else None, "claims": claims,
                "claims_over": p["claims_over"], "offered": offered}

    def nobody_can_read(self, user):
        p = self.s["people"].get(user)
        return not (p and p["lists"] and active(p["lists"][-1]))

    def opening(self, key, found):
        if found["too_new"]:
            return "too_new"
        tries = self.own["bad_seals"]
        # A seal that opens wins over the count; a key that is not counted has no tries used.
        if not found["sealed"] and tries.get(key, 0) > BAD_SEAL_TRIES:
            return "damaged"
        if (self.own["unreadable"] or self.own["status"] not in ("listed", "stopped")
                or not found["author_known"] or not found["sealed"]):
            return "waiting"
        return "damaged" if found["damaged"] else "open"


# ---- cases

def filled(value):
    """Write out `{"fill": n}` entries (n devices added and removed again, by d1) and
    `{"fill_chain": n}` records (n "on" records of pat)."""
    if isinstance(value, list):
        out = []
        for one in value:
            if isinstance(one, dict) and "fill" in one:
                for i in range(one["fill"]):
                    for kind, h in (("add", "f%d" % i), ("remove", "f%d-" % i)):
                        out.append({"hash": h, "kind": kind, "role": "app", "device": "f%d" % i,
                                    "seal": "s-f%d" % i, "by": "d1"})
            elif isinstance(one, dict) and "fill_chain" in one:
                for n in range(1, one["fill_chain"] + 1):
                    out.append({"number": n, "hash": "r%d" % n, "kind": "on", "user": "pat",
                                "device": "p1", "generation": 20, "bytes": "r%d" % n})
            else:
                out.append(filled(one))
        return out
    if isinstance(value, dict):
        return {k: filled(v) for k, v in value.items()}
    return value


def run_step(rules, step):
    """Do one step and return its answer."""
    step = filled({k: v for k, v in step.items() if k != "tasks"})
    kind = step["type"]
    if kind == "outgoing":
        answer = None
        for _ in range(step.get("repeat", 1)):
            answer = rules.outgoing(step["message"], step["now"])
        return answer
    if kind == "key_made":
        rules.key_made(step["message"], step["now"], step["key"])
        return None
    args = {k: v for k, v in step.items() if k != "type"}
    if kind == "mode":
        c = rules.s["chats"].get(step["chat"])
        return rules.mode_of(c) if c else {"type": "readable"}
    if kind == "opening":
        return rules.opening(**args)
    if kind == "chat_ids":
        return sorted(rules.s["chats"])
    if kind == "drafts":
        return sorted(rules.s["outbox"])
    if kind == "turning":
        turning = rules.s["chats"].get(step["chat"], {}).get("turning")
        return ("on" if turning["on"] else "off") if turning else None
    if kind == "finishing":
        c = rules.s["chats"].get(step["chat"])
        return bool(c) and rules.finishing(c)
    if kind == "finishing_unknown":
        return rules.finishing(new_chat(""))
    if kind == "devices_offer":
        return rules.devices_offer(step["user"])
    if kind in ("may_repair", "may_hand_over"):
        return getattr(rules, kind)(args["head"], args["target"])
    if kind == "seen":
        return rules.seen(args["chat"], args["with"])
    if kind == "note_to_write":
        return rules.note()
    if kind == "note_owed":
        return rules.note_owed()
    if kind in ("ask_about", "is_app_device", "is_app_device_at", "nobody_can_read"):
        return getattr(rules, kind)(**args)
    return rules.apply(step)


def run_case(case):
    """(the tasks after each given step, what `then` must say)"""
    start = case.get("start")
    if start and "state" in start:
        try:
            rules = Rules(load(filled(start["state"])))
        except Damaged:
            return [], {"error": "damaged"}
        except TooNew:
            return [], {"error": "too_new"}
    else:
        rules = Rules(**(start or {}))
    tasks = []
    for step in case["given"]:
        run_step(rules, step)
        tasks.append(copy.deepcopy(rules.s["todo"]))
    answer = run_step(rules, case["when"]) if case.get("when") else None
    assert load(rules.s) == rules.s, "what is saved loads again as the same state"
    return tasks, {"answer": answer, "tasks": rules.s["todo"], "state": rules.s}


def compact(value):
    return json.dumps(value, separators=(",", ":"), sort_keys=True, ensure_ascii=False)


def replay(path):
    """One written life of a device: the differences. Every step is saved, so `saves` goes up."""
    life = json.loads(path.read_text())
    rules = Rules(**life["start"])
    for i, step in enumerate(life["steps"]):
        args = {k: v for k, v in step.items() if k not in ("answer", "sha", "state")}
        got = run_step(rules, args)
        rules.s["saves"] += 1
        text = compact(rules.s)
        if (compact(got) != compact(step["answer"])
                or hashlib.sha256(text.encode()).hexdigest() != step["sha"]
                or "state" in step and compact(step["state"]) != text):
            return ["%s: step %d %s: %s" % (path.name, i, step["type"], compact(got))]
    if compact(rules.s) != compact(life["end"]):
        return ["%s: the state at the end" % path.name]
    return []


def main(argv):
    data = json.loads(FILE.read_text())
    if argv == ["--write"]:
        lines = []
        for case in data["cases"]:
            tasks, then = run_case(case)
            for step, after_step in zip(case["given"], tasks):
                step["tasks"] = after_step
            case["then"] = then
            lines.append(compact(case))
        FILE.write_text('{"about":%s,"cases":[\n%s\n]}\n'
                        % (json.dumps(data["about"]), ",\n".join(lines)))
        print("wrote %d cases" % len(lines))
        return 0
    if argv[:1] != ["--check"] or len(argv) > 2:
        print(__doc__)
        return 2
    failed = 0
    for case in data["cases"]:
        tasks, then = run_case(case)
        name = "%s / %s" % (case["table"], case["name"])
        for i, (step, got) in enumerate(zip(case["given"], tasks)):
            if step.get("tasks") != got:
                failed += 1
                print("%s: tasks after given step %d: %s" % (name, i, compact(got)))
        for key, got in then.items():
            if compact(case["then"].get(key)) != compact(got):
                failed += 1
                print("%s: %s: %s" % (name, key, compact(got)))
    lives = sorted((pathlib.Path(argv[1]) if argv[1:] else HERE / "runs").glob("*.json"))
    for path in lives:
        for line in replay(path):
            failed += 1
            print(line)
    print("%d cases, %d written runs, %d differences" % (len(data["cases"]), len(lives), failed))
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
