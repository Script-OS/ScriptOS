# Conservative direct-call depth: depth(f) = stack(f) + max(depth(g)) over
# annotated jal/jalr callees, stopping at stack-domain boundaries.
# Input is tab-separated so long Rust v0 names are not split:
#   SIZE <symbol> <bytes>
#   FUNC <symbol> <hex_addr> <dec_size>
#   CALL <caller> <callee>
#   ROOT <name>
#   BOUNDARY <name>
#   LIMIT <bytes>
BEGIN {
    FS = "\t"
    limit = 24576
}
/^#/ || NF == 0 { next }
$1 == "LIMIT" { limit = $2 + 0; next }
$1 == "SIZE" {
    sym = normalize($2)
    bytes = $3 + 0
    if (sym != "" && (!(sym in size) || bytes > size[sym])) size[sym] = bytes
    next
}
$1 == "FUNC" {
    sym = normalize($2)
    if (sym == "") next
    addr[sym] = $3
    fnsz[sym] = $4 + 0
    next
}
function normalize(sym) {
    sub(/\+0x[0-9a-fA-F]+$/, "", sym)
    sub(/\.llvm\.[0-9]+$/, "", sym)
    return sym
}
$1 == "CALL" {
    caller = normalize($2)
    target = normalize($3)
    if (caller == "" || target == "" || caller == target) next
    # ncall[caller]+0: a bare ncall[caller] in SUBSEP concat is "" not 0, so the
    # first CALL is stored under caller SUBSEP "" and never retrieved as i=0.
    idx = ncall[caller] + 0
    callee[caller SUBSEP idx] = target
    ncall[caller] = idx + 1
    next
}
$1 == "BOUNDARY" {
    boundary[$2] = 1
    next
}
$1 == "ROOT" {
    roots[nroot++] = $2
    next
}
function name_matches(sym, name) {
    if (sym == "" || name == "") return 0
    if (sym == name) return 1
    if (match(sym, "[0-9]" name "$")) return 1
    if (match(sym, "[0-9]" name "[A-Z][0-9A-Za-z_]*$")) return 1
    return 0
}
function is_boundary(sym,    i) {
    if (sym ~ /_end$/) return 1
    for (i in boundary) {
        if (name_matches(sym, i)) return 1
    }
    return 0
}
function resolve_root(name,    s, hits, hit) {
    hits = 0
    hit = ""
    if (name in size && name in fnsz) return name
    for (s in fnsz) {
        if (name_matches(s, name)) {
            hits++
            hit = s
        }
    }
    if (hits == 1) return hit
    return ""
}
function depth(sym,    d, i, key, c, cd, best, mine, child) {
    if (is_boundary(sym)) return 0
    if (seen[sym] == 1) return 0
    if (computed[sym]) return memo[sym]
    if (!(sym in size)) {
        if (sym ~ /^__scriptos_uaccess_/ || sym ~ /^_uaccess_/ || sym == "uaccess_fatal_hook") {
            size[sym] = 0
        } else {
            missing = sym
            return -1
        }
    }
    seen[sym] = 1
    mine = size[sym]
    best = 0
    child = ""
    for (i = 0; i < ncall[sym] + 0; i++) {
        key = sym SUBSEP i
        c = callee[key]
        if (c == "" || is_boundary(c)) continue
        cd = depth(c)
        if (cd < 0) {
            seen[sym] = 0
            return -1
        }
        if (cd > best) {
            best = cd
            child = c
        }
    }
    seen[sym] = 0
    d = mine + best
    computed[sym] = 1
    memo[sym] = d
    hottest[sym] = child
    return d
}
function print_hottest(sym,    chain, walk) {
    chain = sym
    walk = hottest[sym]
    while (walk != "") {
        chain = chain " -> " walk
        walk = hottest[walk]
    }
    printf "  path %s\n", chain
}
END {
    failed = 0
    for (i = 0; i < nroot; i++) {
        name = roots[i]
        missing = ""
        split("", computed)
        split("", memo)
        split("", seen)
        split("", hottest)
        sym = resolve_root(name)
        if (sym == "") {
            printf "FAIL %s unresolved\n", name
            failed = 1
            continue
        }
        d = depth(sym)
        if (d < 0) {
            printf "FAIL %s missing-size %s via %s\n", name, missing, sym
            failed = 1
            continue
        }
        status = (d <= limit) ? "OK" : "FAIL"
        if (d > limit) failed = 1
        printf "%s %s %d\n", status, name, d
        if (d > limit || print_path + 0) print_hottest(sym)
    }
    if (failed) exit 1
}
