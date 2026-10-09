# Extract conservative edges from LLVM RV64 no-alias disassembly. Resolve PCs
# against actual instruction/label addresses, never against decorative <symbol>
# comments. Only exact local non-linking branches stay inside the current frame.
# AUIPC + JALR is accepted only as an adjacent, register-matched PC-relative pair.
# Other indirect transfers remain UNKNOWN (including compiler jump tables).
# FUNC records from the same ELF precede the disassembly. Global NOTYPE labels
# inside a function (uaccess fault sites) do not start another stack frame.
BEGIN { count = 0 }
$1 == "FUNC" {
    start = hex($3)
    end = start + $4
    if (end > function_end[start]) function_end[start] = end
    if (!((start SUBSEP $2) in function_symbol)) {
        function_symbol[start SUBSEP $2] = 1
        function_count[start]++
        function_name[start] = $2
    }
    next
}
function hex(text,    i, digit, value) {
    sub(/^0x/, "", text)
    value = 0
    for (i = 1; i <= length(text); i++) {
        digit = index("0123456789abcdef", tolower(substr(text, i, 1))) - 1
        if (digit < 0) return -1
        value = value * 16 + digit
    }
    return value
}
/^[0-9a-fA-F]+ </ {
    s = index($0, "<")
    e = index($0, ">")
    if (s && e > s) {
        name = substr($0, s + 1, e - s - 1)
        address = hex($1)
        # LLVM may print a same-address NOTYPE extent label as the header.
        # Use the sole actual FUNC identity; never guess among FUNC aliases.
        if (!((address SUBSEP name) in function_symbol) && function_count[address] == 1)
            name = function_name[address]
        if (name !~ /^\.L/ && !(address > current_start && address < current_end)) {
            current = name
            current_start = address
            current_end = (address in function_end) ? function_end[address] : address
            label[address] = name
        }
    }
    next
}
current != "" && /^[[:space:]]*[0-9a-fA-F]+:/ {
    site = $1
    sub(/:$/, "", site)
    pc = hex(site)
    owner[pc] = current
    op = $2
    args = $0
    sub(/^[^:]+:[[:space:]]*[^[:space:]]+[[:space:]]*/, "", args)
    sub(/[[:space:]]*<.*$/, "", args)
    gsub(/[[:space:]]/, "", args)
    n = split(args, operand, /,/)
    transfer = 0
    pair = 0
    linked = 0
    target = -1
    if (op == "jal" || op == "c.j" || op ~ /^(beq|bne|blt|bge|bltu|bgeu|c.beqz|c.bnez)$/) {
        transfer = 1
        linked = (op == "jal" && operand[1] != "zero")
        # LLVM prints a resolved absolute PC, even with --no-print-imm-hex.
        if (operand[n] ~ /^0x[0-9a-fA-F]+$/) target = hex(operand[n])
    } else if (op == "jalr" || op == "c.jr" || op == "c.jalr") {
        if (!((op == "jalr" && args == "zero,0(ra)") || (op == "c.jr" && args == "ra"))) {
            transfer = 1
            linked = (op == "c.jalr" || (op == "jalr" && operand[1] != "zero"))
            if (op == "jalr" && previous_owner == current && previous_op == "auipc" \
                && previous_pc + 4 == pc && operand[2] ~ /^-?[0-9]+\([a-z0-9]+\)$/) {
                split(operand[2], indirect, /[()]/)
                if (indirect[2] == previous_reg) {
                    target = previous_pc + previous_imm * 4096 + indirect[1]
                    target -= target % 2
                    pair = 1
                }
            }
        }
    }
    if (transfer) {
        caller[count] = current
        callsite[count] = site
        destination[count] = target
        link[count] = linked
        paired[count] = pair
        if (target >= 0) incoming[target] = 1
        count++
    }
    previous_owner = current
    previous_pc = pc
    previous_op = op
    previous_reg = operand[1]
    previous_imm = operand[2] + 0
    if (op == "auipc" && previous_imm >= 524288) previous_imm -= 1048576
}
END {
    for (i = 0; i < count; i++) {
        target = destination[i]
        current = caller[i]
        # A branch into JALR could bypass AUIPC and supply another base.
        if (paired[i] && hex(callsite[i]) in incoming) target = -1
        if (target >= 0 && target in owner) {
            if (!link[i] && owner[target] == current) continue
            if (target in label) {
                printf "CALL\t%s\t%s\n", current, label[target]
                continue
            }
        }
        printf "UNKNOWN\t%s\t%s\n", current, callsite[i]
    }
}
