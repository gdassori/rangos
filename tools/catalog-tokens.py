#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Token cost of the entries of a CLI catalogue (D07.5, T07.4): the ceiling is a mean of
80 tokens per entry.

Usage: tools/catalog-tokens.py [--bytes] <file.cat | directory>...

An entry is its first line and the indented lines after it, as `vw catalog find` prints
them; comments and blank lines are not part of an entry. A directory is its *.cat files.

  (no option)  count each entry with tiktoken, encoding cl100k_base, and print the number of
               entries, the mean and the largest. Exit 1 if the mean is above 80. Needs the
               Python package tiktoken, which downloads its encoding file the first time
               it is used: exit 3 if either is not available, with nothing counted.
  --bytes      no tokenizer: print the mean and the largest entry in bytes of UTF-8. Exit 1
               if the mean is above 80 bytes.

Why the bytes are a bound: cl100k_base is a byte-pair encoding. It splits a text into
tokens that each stand for one byte or more of its UTF-8 form, so a text of n bytes is
never more than n tokens. A mean of at most 80 bytes per entry therefore implies a mean of
at most 80 tokens, whatever the entries say. It is far from tight (prose is about four
bytes per token); the real count is what the first form prints.
"""
import os
import sys

CEILING = 80


def entries(path):
    """[(name, text)] of one .cat file."""
    found, current = [], None
    with open(path, encoding="utf-8") as f:
        for line in f:
            if not line.strip() or line.lstrip().startswith("#"):
                continue
            if line[0] in " \t":
                if current is not None:
                    current[1] += line
            else:
                current = [line.split()[0], line]
                found.append(current)
    return [(name, text) for name, text in found]


def files(arg):
    if os.path.isdir(arg):
        return sorted(os.path.join(arg, f) for f in os.listdir(arg) if f.endswith(".cat"))
    return [arg]


def main():
    args = sys.argv[1:]
    by_bytes = "--bytes" in args
    paths = [a for a in args if a != "--bytes"]
    if not paths or any(a.startswith("-") for a in paths):
        sys.exit(__doc__.split("\n\n")[1])
    found = [e for arg in paths for f in files(arg) for e in entries(f)]
    if not found:
        sys.exit("catalog-tokens: no entry in " + " ".join(paths))
    size = [len(text.encode("utf-8")) for _, text in found]
    mean_bytes = sum(size) / len(found)
    if by_bytes:
        big = max(range(len(found)), key=lambda i: size[i])
        print(f"entries {len(found)}, mean {mean_bytes:.1f} bytes, largest {size[big]} bytes ({found[big][0]}); "
              f"an entry of n bytes is at most n cl100k tokens, ceiling {CEILING}")
        sys.exit(1 if mean_bytes > CEILING else 0)
    try:
        import tiktoken

        enc = tiktoken.get_encoding("cl100k_base")
    except Exception as e:  # not installed, or its encoding file cannot be fetched
        print(f"catalog-tokens: tiktoken cl100k_base is not available ({type(e).__name__}): nothing counted", file=sys.stderr)
        sys.exit(3)
    count = [len(enc.encode(text)) for _, text in found]
    mean = sum(count) / len(found)
    big = max(range(len(found)), key=lambda i: count[i])
    print(f"entries {len(found)}, mean {mean:.1f} tokens (tiktoken cl100k_base), largest {count[big]} tokens ({found[big][0]}); "
          f"mean {mean_bytes:.1f} bytes, {mean_bytes / mean:.2f} bytes per token; ceiling {CEILING}")
    sys.exit(1 if mean > CEILING else 0)


if __name__ == "__main__":
    main()
