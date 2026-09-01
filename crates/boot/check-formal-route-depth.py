#!/usr/bin/env python3
import argparse
import re
import sys


SYMBOL_LINE = re.compile(
    r"^\s*\d+:\s+([0-9a-fA-F]+)\s+\d+\s+FUNC\s+\w+\s+\w+\s+\d+\s+(\S+)\s*$"
)
STACK_LINE = re.compile(r"^\s*([0-9]+)\s+(\S+)\s*$")
INSTR_LINE = re.compile(r"^\s*([0-9a-fA-F]+):\s*(.*?)\s*$")
TARGET_LABEL = re.compile(r"<([^>]+)>")


def fail(message: str) -> "NoReturn":
    print(f"formal route-depth gate: {message}", file=sys.stderr)
    raise SystemExit(1)


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser()
    parser.add_argument("--symbols-file", required=True)
    parser.add_argument("--stack-sizes-file", required=True)
    parser.add_argument("--disassembly-file", required=True)
    parser.add_argument("--route", action="append", default=[])
    parser.add_argument("--switch", required=True)
    parser.add_argument("--limit", required=True, type=int)
    return parser.parse_args()


def load_symbol_table(path: str) -> tuple[dict[str, int], dict[int, str]]:
    symbols: dict[str, int] = {}
    addresses: dict[int, str] = {}
    with open(path, "r", encoding="utf-8") as handle:
        for raw in handle:
            line = raw.strip()
            if not line:
                continue
            match = SYMBOL_LINE.match(raw)
            if not match:
                fail(f"malformed symbol record: {line}")
            address = int(match.group(1), 16)
            name = match.group(2)
            if name in symbols:
                fail(f"duplicate symbol: {name}")
            if address in addresses:
                fail(f"duplicate symbol address: 0x{address:x}")
            symbols[name] = address
            addresses[address] = name
    return symbols, addresses


def load_stack_sizes(path: str) -> dict[str, int]:
    sizes: dict[str, int] = {}
    with open(path, "r", encoding="utf-8") as handle:
        for raw in handle:
            line = raw.strip()
            if not line:
                continue
            match = STACK_LINE.match(raw)
            if not match:
                fail(f"malformed stack-size record: {line}")
            size = int(match.group(1))
            name = match.group(2)
            if name in sizes:
                fail(f"duplicate stack-size record: {name}")
            sizes[name] = size
    return sizes


def parse_routes(values: list[str]) -> dict[str, str]:
    routes: dict[str, str] = {}
    for item in values:
        if ":" not in item:
            fail(f"malformed route binding: {item}")
        name, symbol = item.split(":", 1)
        if not name or not symbol:
            fail(f"malformed route binding: {item}")
        routes[name] = symbol
    return routes


def load_disassembly(path: str, addresses: dict[int, str]) -> dict[str, set[str]]:
    sorted_addresses = sorted(addresses)
    graph: dict[str, set[str]] = {name: set() for name in addresses.values()}

    def function_for(address: int) -> str | None:
        current = None
        for candidate in sorted_addresses:
            if candidate > address:
                break
            current = candidate
        if current is None:
            return None
        return addresses[current]

    with open(path, "r", encoding="utf-8") as handle:
        for raw in handle:
            stripped = raw.strip()
            if not stripped:
                continue
            match = INSTR_LINE.match(raw)
            if not match:
                continue
            address = int(match.group(1), 16)
            function = function_for(address)
            if function is None:
                continue
            text = match.group(2).strip()
            normalized = re.sub(r"\s+", " ", text)
            lower = normalized.lower()

            if "memcpy" in lower or "copy_nonoverlapping" in lower:
                fail("aggregate-copy helper is not permitted on the formal route")

            if lower.startswith("jalr ") and "0(ra)" in lower:
                continue
            if lower == "c.jr ra" or lower == "ret":
                continue
            if lower.startswith("jalr "):
                fail("unknown indirect call is not permitted on the formal route")

            target = TARGET_LABEL.search(normalized)
            if target is None:
                continue
            target_name = target.group(1)
            if target_name not in addresses.values():
                fail(f"call target is missing from the formal symbol table: {target_name}")
            graph.setdefault(function, set()).add(target_name)

    return graph


def reachable_depth(
    graph: dict[str, set[str]],
    sizes: dict[str, int],
    switch: str,
    node: str,
    stack: tuple[str, ...] = (),
) -> int:
    if node != switch and node not in sizes:
        fail(f"missing stack-size record: {node}")
    if node in stack:
        fail(f"call cycle detected: {' -> '.join(stack + (node,))}")

    path = stack + (node,)
    best = 0 if node == switch else sizes[node]
    for target in graph.get(node, ()):
        target_depth = reachable_depth(graph, sizes, switch, target, path)
        candidate = (0 if node == switch else sizes[node]) + target_depth
        if candidate > best:
            best = candidate
    return best


def main() -> int:
    args = parse_args()
    routes = parse_routes(args.route)
    if not routes:
        fail("at least one route binding is required")

    symbols, addresses = load_symbol_table(args.symbols_file)
    sizes = load_stack_sizes(args.stack_sizes_file)
    graph = load_disassembly(args.disassembly_file, addresses)

    if args.switch not in symbols:
        fail(f"formal switch symbol is missing: {args.switch}")

    for name, symbol in routes.items():
        if symbol not in symbols:
            fail(f"formal route is missing symbol: {name}:{symbol}")
        depth = reachable_depth(graph, sizes, args.switch, symbol)
        if depth > args.limit:
            fail(f"formal route depth exceeds limit for {name}:{symbol}: {depth} > {args.limit}")

    return 0


if __name__ == "__main__":
    raise SystemExit(main())
