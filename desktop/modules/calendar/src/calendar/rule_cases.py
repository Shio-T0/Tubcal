"""Writes rule_cases.txt: made-up rules and when they come, by python-dateutil.

    uv run --no-project --with python-dateutil python rule_cases.py > rule_cases.txt
"""
import random
from datetime import datetime, timedelta

from dateutil.rrule import rrulestr

random.seed(1231)
DAYS = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"]


def some(pool, most):
    return ",".join(str(x) for x in sorted(random.sample(list(pool), random.randint(1, most)), key=str))


def rule():
    f = random.choice(["YEARLY", "MONTHLY", "WEEKLY", "DAILY", "HOURLY", "MINUTELY"])
    r = [f"FREQ={f}"]
    if random.random() < 0.6:
        r.append(f"INTERVAL={random.randint(1, 6)}")
    if random.random() < 0.3:
        r.append(f"WKST={random.choice(DAYS)}")
    if random.random() < 0.3:
        r.append(f"BYMONTH={some(range(1, 13), 4)}")
    pick = random.random()
    if f == "YEARLY" and pick < 0.2:
        r.append(f"BYWEEKNO={some([1, 2, 10, 25, 52, 53, -1, -3], 3)}")
        # without a weekday dateutil takes the whole week, and the RFC the start's weekday
        r.append(f"BYDAY={some(DAYS, 3)}")
    elif f == "YEARLY" and pick < 0.35:
        r.append(f"BYYEARDAY={some([1, 60, 100, 200, 366, -1, -100], 3)}")
    elif f != "WEEKLY" and pick < 0.55:
        r.append(f"BYMONTHDAY={some([1, 2, 13, 15, 28, 29, 30, 31, -1, -2, -31], 4)}")
        if random.random() < 0.3:
            r.append(f"BYDAY={some(DAYS, 3)}")
    elif pick < 0.85:
        if f in ("YEARLY", "MONTHLY") and random.random() < 0.6:
            r.append("BYDAY=" + ",".join(f"{random.choice([1, 2, 3, 4, 5, -1, -2])}{d}" for d in random.sample(DAYS, random.randint(1, 2))))
        else:
            r.append(f"BYDAY={some(DAYS, 4)}")
    if f in ("DAILY", "WEEKLY", "MONTHLY", "YEARLY") and random.random() < 0.2:
        r.append(f"BYHOUR={some(range(24), 3)}")
        if random.random() < 0.5:
            r.append(f"BYMINUTE={some([0, 15, 30, 45], 2)}")
    # in a series' first week dateutil counts from the start, not from the week's first day
    if f in ("MONTHLY", "YEARLY") and any(x.startswith("BY") for x in r) and random.random() < 0.3:
        r.append(f"BYSETPOS={some([1, 2, 3, -1, -2], 2)}")
    if random.random() < 0.3:
        r.append(f"COUNT={random.randint(1, 30)}")
    return ";".join(r)


for _ in range(700):
    start = datetime(random.randint(2015, 2030), random.randint(1, 12), random.randint(1, 28), random.randint(0, 23), random.choice([0, 5, 30]))
    text = rule()
    end = start + timedelta(days=365 * 12)
    got = []
    for t in rrulestr(text, dtstart=start):
        if t > end or len(got) == 25:
            break
        got.append(t.strftime("%Y%m%dT%H%M%S"))
    print(start.strftime("%Y%m%dT%H%M%S"), text, ",".join(got), sep="|")
