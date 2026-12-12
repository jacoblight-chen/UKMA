def fnv1a_32(path: str) -> int:
    h = 2166136261
    for b in path.encode("utf-8"):
        h ^= b
        h = (h * 16777619) & 0xFFFFFFFF
    return 20000 + (h % 10000)


for p in [
    r"e:\memory\UKMA",
    r"E:\memory\UKMA",
    r"e:/memory/UKMA",
    "e:\\memory\\UKMA",
]:
    print(repr(p), "->", fnv1a_32(p))
