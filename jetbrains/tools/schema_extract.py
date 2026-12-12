import json, os

base = r"e:\memory\UKMA\contracts\mcp\tools"
for op in ["code.find_symbols", "code.analyze_repository", "code.get_analysis_job", "code.cancel_analysis_job"]:
    p = os.path.join(base, "ukma_%s_v1.input.schema.json" % op.replace(".", "_"))
    with open(p, encoding="utf-8") as f:
        s = json.load(f)
    walk_done = set()
    def walk(node, label):
        if id(node) in walk_done:
            return
        walk_done.add(id(node))
        req = node.get("required")
        props = list(node.get("properties", {}).keys())
        if req or props:
            print("%s [%s]: required=%s props=%s" % (op, label, req, props))
        for k, v in node.get("properties", {}).items():
            if isinstance(v, dict):
                walk(v, k)
    walk(s, "root")
    defs = s.get("$defs") or s.get("definitions") or {}
    for name, d in defs.items():
        walk(d, "def:" + name)
    print()
