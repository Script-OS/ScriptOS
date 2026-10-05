#!/bin/sh
# ScriptOS 目标架构债务门（PLAN P0-C）。
#
# 默认模式允许仓库中已经登记的 POC 债务，但任何类别都只能减少、不能增加：
#   sh crates/boot/check-architecture-debt.sh
# 最终收敛或单独审计某次大迁移时要求全部归零：
#   sh crates/boot/check-architecture-debt.sh --expect-zero
# 加 --details 会打印每个非零类别的精确命中位置。
set -eu

SCRIPT_DIR=$(CDPATH= cd -- "$(dirname "$0")" && pwd)
REPO_ROOT=$(CDPATH= cd -- "$SCRIPT_DIR/../.." && pwd)
BASELINE="$SCRIPT_DIR/architecture-debt-baseline.tsv"

EXPECT_ZERO=0
DETAILS=0
for arg in "$@"; do
    case "$arg" in
        --expect-zero) EXPECT_ZERO=1 ;;
        --details) DETAILS=1 ;;
        *)
            echo "unknown argument: $arg" >&2
            exit 2
            ;;
    esac
done

if ! command -v rg >/dev/null 2>&1; then
    echo "architecture debt check requires rg" >&2
    exit 2
fi
if [ ! -f "$BASELINE" ]; then
    echo "architecture debt baseline missing: $BASELINE" >&2
    exit 2
fi

cd "$REPO_ROOT"

RG_SCOPE="crates"
FAIL=0

baseline_for() {
    awk -v wanted="$1" '
        $1 == wanted { print $2; found = 1; exit }
        END { if (!found) exit 1 }
    ' "$BASELINE"
}

check_debt() {
    name=$1
    pattern=$2
    description=$3

    if matches=$(rg -n \
        -g '*.rs' -g '*.S' -g '*.sh' -g '*.toml' \
        -g '!crates/boot/target/**' \
        -g '!crates/boot/check-architecture-debt.sh' \
        -g '!crates/boot/verify-*.sh' \
        -g '!crates/boot/*_retry.sh' \
        -e "$pattern" $RG_SCOPE
    ); then
        rg_status=0
    else
        rg_status=$?
    fi
    case "$rg_status" in
        0) ;;
        1) matches= ;;
        *)
            printf 'architecture debt scan failed: category=%s rg_status=%s\n' \
                "$name" "$rg_status" >&2
            exit 2
            ;;
    esac

    if [ "$rg_status" -eq 0 ] && [ -n "$matches" ]; then
        case "$name" in
            pid_message_ipc|raw_hpa_gpa|fixed_megapage)
                if filtered_matches=$(printf '%s\n' "$matches" | LC_ALL=C awk -v category="$name" '
                    function is_pid_token(token) {
                        return token == "Message" || token == "recver_pid" ||
                            token == "sender_pid" || token ~ /^[A-Z][A-Z0-9_]*_PID$/
                    }
                    function is_host_pid(token) {
                        return token == "ECHO_PID" || token == "TAIL_PID" ||
                            token == "QEMU_PID" || token == "TIMER_PID" ||
                            token == "INJECT_PID" || token == "RUN_SH_PID"
                    }
                    function parse_match(record, first_colon, rest, second_colon) {
                        first_colon = index(record, ":")
                        if (!first_colon) return 0
                        rest = substr(record, first_colon + 1)
                        second_colon = index(rest, ":")
                        if (!second_colon || substr(rest, 1, second_colon - 1) !~ /^[0-9]+$/) return 0
                        path = substr(record, 1, first_colon - 1)
                        source = substr(rest, second_colon + 1)
                        return 1
                    }
                    function flush_token() {
                        if (token != "") {
                            if (!(category == "pid_message_ipc" && path == "crates/boot/run.sh" && is_host_pid(token)))
                                cleaned = cleaned token
                            token = ""
                        }
                    }
                    {
                        path = ""; source = ""; cleaned = ""; token = ""
                        if (!parse_match($0)) {
                            print "architecture debt output parse failed" > "/dev/stderr"
                            exit 2
                        }
                        if (category == "pid_message_ipc" && path == "crates/boot/run.sh") {
                            for (i = 1; i <= length(source); i++) {
                                char = substr(source, i, 1)
                                if (char ~ /[[:alnum:]_]/) token = token char
                                else { flush_token(); cleaned = cleaned char }
                            }
                            flush_token()
                            keep = 0
                            for (i = 1; i <= length(cleaned); i++) {
                                char = substr(cleaned, i, 1)
                                if (char ~ /[[:alnum:]_]/) token = token char
                                else {
                                    if (is_pid_token(token)) keep = 1
                                    token = ""
                                }
                            }
                            if (is_pid_token(token)) keep = 1
                            if (!keep) next
                        }
                        if (category == "pid_message_ipc" &&
                            ((path == "crates/system-services/src/bin/process-manager.rs" && source == "//! It does not implement workspace assembly and does not inherit the legacy PID/Message PM. The") ||
                             (path == "crates/system-services/src/lib.rs" && source == "//! frozen `sos-services` regression runtime: no PID routing, legacy Message, QEMU-loader address,"))) next
                        if (category == "raw_hpa_gpa" &&
                            ((path == "crates/hivebase/src/boot_block.rs" && source == "/// distinct: QEMU M1 currently supplies a coherent HPA-backed mapping, but the request engine never") ||
                             (path == "crates/sos-kernel/src/boot_materializer.rs" && source == "/// backing authority；`BootResidentPageFact` 中的 GPA 只能作为已验证历史事实读取。"))) next
                        if (category == "fixed_megapage" &&
                            ((path == "crates/hivebase/src/platform.rs" && source == "        const HALF: u64 = 0x20_0000;") ||
                             (path == "crates/packaging/tests/native_deployment_realms.rs" && source == "        .place(&[0x20_0000, 0x40_0000][..plan.members().len()])"))) next
                        print $0
                    }
                '); then
                    matches=$filtered_matches
                else
                    echo "architecture debt classification failed: category=$name" >&2
                    exit 2
                fi
                ;;
        esac
    fi

    if [ "$rg_status" -eq 0 ] && [ -n "$matches" ]; then
        if count_output=$(wc -l <<EOF
$matches
EOF
        ); then
            :
        else
            count_status=$?
            printf 'architecture debt count failed: category=%s stage=wc status=%s\n' \
                "$name" "$count_status" >&2
            exit 2
        fi
        count=${count_output#"${count_output%%[! ]*}"}
        case "$count" in
            ''|*[!0-9]*)
                printf 'architecture debt count failed: category=%s stage=parse output=%s\n' \
                    "$name" "$count_output" >&2
                exit 2
                ;;
        esac
        while [ "${count#0}" != "$count" ]; do
            count=${count#0}
        done
        [ -n "$count" ] || count=0
        if ! [ "$count" -ge 0 ] 2>/dev/null; then
            printf 'architecture debt count failed: category=%s stage=range output=%s\n' \
                "$name" "$count_output" >&2
            exit 2
        fi
    else
        count=0
    fi

    if [ "$EXPECT_ZERO" -eq 1 ]; then
        limit=0
    else
        limit=$(baseline_for "$name") || {
            echo "baseline has no category: $name" >&2
            exit 2
        }
    fi

    if [ "$count" -gt "$limit" ]; then
        state=REGRESSION
        FAIL=1
    elif [ "$count" -eq 0 ]; then
        state=CLEARED
    else
        state=DEBT
    fi
    printf '%-24s current=%-5s limit=%-5s %-10s %s\n' \
        "$name" "$count" "$limit" "$state" "$description"

    if [ "$DETAILS" -eq 1 ] && [ "$count" -ne 0 ]; then
        printf '%s\n' "$matches"
    fi
}

check_debt \
    legacy_syscall \
    '\bSYSCALL_(PRINT|YIELD|IPC_SEND|IPC_RECV|PROCESS_CREATE|MAP_BLOCK|UNMAP_BLOCK|PROCESS_EXIT|WATCH|TIME|GETCHAR|WORKSPACE)\b' \
    '历史 0-12 syscall 定义、wrapper 或消费者'
check_debt \
    pid_message_ipc \
    '\b(Message|recver_pid|sender_pid|[A-Z][A-Z0-9_]*_PID)\b' \
    'PID/Message 作为路由、身份或服务发现'
check_debt \
    process_context \
    '\bProcessContext\b' \
    'Process 同时承担 Thread/trap/wait 状态'
check_debt \
    fixed_megapage \
    '\b(MEGAPAGE|map_block|unmap_block)\b|0x0?20_?0000' \
    '固定 2MiB 用户映射原语或布局'
check_debt \
    raw_console \
    '\b(SYSCALL_PRINT|SYSCALL_GETCHAR|console_getchar)\b' \
    '普通进程 raw console syscall/固件输入'
check_debt \
    production_verify \
    '\bVERIFY\b|interactive-debug|mode_(verify|normal)|MODE_(VERIFY|NORMAL)' \
    '生产源中的 VERIFY/NORMAL 场景分支'
check_debt \
    direct_srst \
    '\b(SRST|sbi_shutdown|SBI_EXT_SRST)\b|0x53525354' \
    '非 HiveBase MachineShutdownOperation 的 SRST 路径'
check_debt \
    qemu_exec_loader \
    '-device[[:space:]]+loader,file=.*(sos-kernel|service-|client-|/release/)' \
    'QEMU loader 直接装入 kernel/service/app executable'
check_debt \
    raw_device_mapping \
    '\b(MMIO_(START|SIZE)|RAMDISK_(START|SIZE)|SHARED_CACHE|CACHE_(START|SIZE))\b' \
    '固定 MMIO/RAM disk/cache 可见区域'
check_debt \
    cross_process_uaccess \
    '\b(write_user_via|pending_recv_ptr)\b' \
    '等待后跨上下文写保存的用户地址'
check_debt \
    embedded_scenario \
    '\bfn[[:space:]]+[a-zA-Z0-9_]*_scenario\b|\b[a-zA-Z0-9_]+_scenario\(' \
    '生产服务内嵌固定步骤场景编排'
check_debt \
    raw_hpa_gpa \
    '\b(HPA|GPA)\b|_[HG]PA\b' \
    'VU/服务/启动路径中的裸 HPA/GPA 契约'

if [ "$FAIL" -ne 0 ]; then
    echo "architecture debt regression detected" >&2
    exit 1
fi

if [ "$EXPECT_ZERO" -eq 1 ]; then
    echo "architecture debt is zero"
else
    echo "architecture debt did not increase"
fi
