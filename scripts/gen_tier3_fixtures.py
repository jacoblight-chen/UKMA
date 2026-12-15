"""One-shot generator: copy the pro.security_check_crypto fixture set for the
8 Tier-3 ops (name substitution only — the fixtures share the identical
envelope shape). Run once, then delete (kept in scripts/ for auditability)."""
import os

NAMES = [
    "integer_overflow",
    "null_deref",
    "ssrf",
    "idor",
    "fail_open_verify",
    "fd_path_asymmetry",
    "path_join_absolute_rhs",
    "rest_handler_missing_auth",
]
BASE = os.path.join(os.path.dirname(__file__), "..", "contracts", "fixtures", "v1")
TMPL = "pro.security_check_crypto"

for short in NAMES:
    full = "pro.security_check_" + short
    src_dir = os.path.join(BASE, TMPL)
    dst_dir = os.path.join(BASE, full)
    for sub in ("valid", "invalid"):
        os.makedirs(os.path.join(dst_dir, sub), exist_ok=True)
        for f in os.listdir(os.path.join(src_dir, sub)):
            with open(os.path.join(src_dir, sub, f), encoding="utf-8") as fh:
                text = fh.read()
            with open(
                os.path.join(dst_dir, sub, f.replace(TMPL, full)),
                "w",
                encoding="utf-8",
            ) as out:
                out.write(text.replace(TMPL, full))
    print("fixtures for", full)
