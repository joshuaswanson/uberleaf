"""Sort the entries of a WEB change file into the order they match the WEB source."""

import sys


def entries(text):
    """Split a change file into (preamble_comment + entry) chunks."""
    chunks, current = [], []
    for line in text.splitlines(keepends=True):
        current.append(line)
        if line.startswith("@z"):
            chunks.append("".join(current))
            current = []
    trailing = "".join(current)
    return chunks, trailing


def position(chunk, web_lines):
    lines = chunk.splitlines()
    start = next(i for i, l in enumerate(lines) if l.startswith("@x"))
    first = lines[start + 1]
    for number, line in enumerate(web_lines):
        if line.rstrip("\n") == first:
            return number
    raise SystemExit(f"no match in WEB source for: {first}")


def main():
    web_path, ch_path = sys.argv[1], sys.argv[2]
    web_lines = open(web_path, encoding="latin-1").read().splitlines()
    chunks, trailing = entries(open(ch_path, encoding="latin-1").read())
    chunks.sort(key=lambda c: position(c, web_lines))
    with open(ch_path, "w", encoding="latin-1") as f:
        f.write("".join(chunks) + trailing)


if __name__ == "__main__":
    main()
