# Extract conservative call-graph records from LLVM's RV64 no-alias disassembly.
# Direct symbol+offset jumps stay inside the current frame. Any symbol-free direct
# jump, or indirect jump other than the canonical return, is unresolved until an
# artifact-specific proof classifies it as a local jump or binds an exact callee.
/^[0-9a-fA-F]+ </ {
    s = index($0, "<")
    e = index($0, ">")
    if (s && e > s) {
        name = substr($0, s + 1, e - s - 1)
        if (name !~ /^\.L/) current = name
    }
    next
}
current != "" && /[[:space:]](jalr?|c\.j|c\.jr|c\.jalr)[[:space:]]/ {
    line = $0
    site = $1
    sub(/:$/, "", site)
    has_symbol = 0
    while ((s = index(line, "<")) > 0) {
        rest = substr(line, s + 1)
        e = index(rest, ">")
        if (e == 0) break
        sym = substr(rest, 1, e - 1)
        has_symbol = 1
        local_offset = (index(sym, current "+0x") == 1)
        local_same_nolink = (sym == current && \
            ($0 ~ /[[:space:]]jal[[:space:]]+zero,/ \
             || $0 ~ /[[:space:]]jalr[[:space:]]+zero,/ \
             || $0 ~ /[[:space:]]c\.j[[:space:]]/))
        if (sym != "" && sym !~ /^\.L/ && !local_offset && !local_same_nolink) {
            printf "CALL\t%s\t%s\n", current, sym
        }
        line = substr(rest, e + 1)
    }
    if ($0 ~ /[[:space:]]jalr[[:space:]]/ && has_symbol == 0 \
        && $0 !~ /jalr[[:space:]]+zero,[[:space:]]*0\(ra\)/) {
        printf "UNKNOWN\t%s\t%s\n", current, site
    }
    if ($0 ~ /[[:space:]]jal[[:space:]]/ && has_symbol == 0) {
        printf "UNKNOWN\t%s\t%s\n", current, site
    }
    if ($0 ~ /[[:space:]]c\.j[[:space:]]/ && has_symbol == 0) {
        printf "UNKNOWN\t%s\t%s\n", current, site
    }
    if ($0 ~ /[[:space:]]c\.jalr[[:space:]]/ && has_symbol == 0) {
        printf "UNKNOWN\t%s\t%s\n", current, site
    }
    if ($0 ~ /[[:space:]]c\.jr[[:space:]]/ && has_symbol == 0 \
        && $0 !~ /c\.jr[[:space:]]+ra([[:space:]]|$)/) {
        printf "UNKNOWN\t%s\t%s\n", current, site
    }
}
