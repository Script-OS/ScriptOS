# Conservative call depth: depth(f) = stack(f) + max(depth(g)) over direct
# callees and explicitly mapped indirect callees, stopping at stack-domain
# boundaries. Reachable recursion and unresolved indirect transfers fail closed.
# Input is tab-separated so long Rust v0 names are not split:
#   SIZE <symbol> <bytes>
#   FUNC <symbol> <hex_addr> <dec_size>
#   CALL <caller> <callee>
#   UNKNOWN <caller> <callsite>
#   ICALL <caller> <callsite> <exact_callee>
#   RECURSION_BOUND <self_recursive_symbol> <max_active_frames>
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
    if (caller == "" || target == "") next
    add_call(caller, target)
    next
}
function add_call(caller, target,    idx) {
    # Force the uninitialized counter to numeric zero so the first edge is
    # stored under caller SUBSEP 0 and is retrieved by the depth loop.
    idx = ncall[caller] + 0
    callee[caller SUBSEP idx] = target
    ncall[caller] = idx + 1
}
$1 == "UNKNOWN" {
    caller = normalize($2)
    site = $3
    if (caller == "" || site == "") next
    key = caller SUBSEP site
    unknown_owner[key] = caller
    unknown_site[key] = site
    next
}
$1 == "ICALL" {
    caller = normalize($2)
    site = $3
    target = normalize($4)
    if (caller == "" || site == "" || target == "") next
    mapped_indirect[caller SUBSEP site] = 1
    add_call(caller, target)
    next
}
$1 == "RECURSION_BOUND" {
    sym = normalize($2)
    frames = $3 + 0
    if (sym != "" && frames > 0) recursion_bound[sym] = frames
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
function unresolved_site(sym,    key) {
    for (key in unknown_owner) {
        if (unknown_owner[key] == sym && !(key in mapped_indirect)) {
            unresolved_indirect_caller = sym
            unresolved_indirect_site = unknown_site[key]
            return 1
        }
    }
    return 0
}
function record_cycle(sym,    i, start) {
    start = -1
    for (i = 0; i < stack_depth; i++) {
        if (stack[i] == sym) {
            start = i
            break
        }
    }
    cycle = sym
    if (start >= 0) {
        cycle = stack[start]
        for (i = start + 1; i < stack_depth; i++) cycle = cycle " -> " stack[i]
        cycle = cycle " -> " sym
    }
}
function depth(sym,    d, i, key, c, cd, best, mine, child, self_frames) {
    if (is_boundary(sym)) return 0
    if (active[sym] == 1) {
        record_cycle(sym)
        return -2
    }
    if (computed[sym]) return memo[sym]
    if (!(sym in size)) {
        if (sym ~ /^__scriptos_uaccess_/ || sym ~ /^_uaccess_/ || sym == "uaccess_fatal_hook") {
            size[sym] = 0
        } else {
            missing = sym
            return -1
        }
    }
    if (unresolved_site(sym)) return -3
    active[sym] = 1
    stack[stack_depth++] = sym
    mine = size[sym]
    best = 0
    child = ""
    self_frames = 1
    for (i = 0; i < ncall[sym] + 0; i++) {
        key = sym SUBSEP i
        c = callee[key]
        if (c == "" || is_boundary(c)) continue
        if (c == sym && sym in recursion_bound) {
            if (recursion_bound[sym] > self_frames) self_frames = recursion_bound[sym]
            continue
        }
        cd = depth(c)
        if (cd < 0) {
            active[sym] = 0
            delete stack[--stack_depth]
            return cd
        }
        if (cd > best) {
            best = cd
            child = c
        }
    }
    active[sym] = 0
    delete stack[--stack_depth]
    d = mine * self_frames + best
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
function mark_reachable(sym,    i, c) {
    if (sym == "" || is_boundary(sym) || reachable[sym]) return
    reachable[sym] = 1
    for (i = 0; i < ncall[sym] + 0; i++) {
        c = callee[sym SUBSEP i]
        if (c != "") mark_reachable(c)
    }
}
function print_oversized_frames(sym,    s) {
    if (!(report_oversized_frames + 0)) return
    split("", reachable)
    mark_reachable(sym)
    for (s in reachable) {
        if ((s in size) && size[s] > limit) {
            printf "  oversized-frame %s %d\n", s, size[s]
        }
    }
}
END {
    failed = 0
    for (i = 0; i < nroot; i++) {
        name = roots[i]
        missing = ""
        split("", computed)
        split("", memo)
        split("", active)
        split("", stack)
        split("", hottest)
        stack_depth = 0
        cycle = ""
        unresolved_indirect_caller = ""
        unresolved_indirect_site = ""
        sym = resolve_root(name)
        if (sym == "") {
            printf "FAIL %s unresolved\n", name
            failed = 1
            continue
        }
        d = depth(sym)
        if (d == -1) {
            printf "FAIL %s missing-size %s via %s\n", name, missing, sym
            print_oversized_frames(sym)
            failed = 1
            continue
        }
        if (d == -2) {
            printf "FAIL %s recursive-cycle %s\n", name, cycle
            print_oversized_frames(sym)
            failed = 1
            continue
        }
        if (d == -3) {
            printf "FAIL %s unresolved-indirect %s at %s\n", name, \
                unresolved_indirect_caller, unresolved_indirect_site
            print_oversized_frames(sym)
            failed = 1
            continue
        }
        status = (d <= limit) ? "OK" : "FAIL"
        if (d > limit) failed = 1
        printf "%s %s %d\n", status, name, d
        if (d > limit || print_path + 0) print_hottest(sym)
        print_oversized_frames(sym)
    }
    if (failed) exit 1
}
