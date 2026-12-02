# regex: parses the pattern, then searches each subject with the step budget.

import sys

import host

from errors import RegexError
from matcher import search
from parser import parse
from reader import read

# A search recurses a few frames per step, and a step budget is at most 1000.
sys.setrecursionlimit(20000)


def main():
    pattern, budget, subjects = read()
    try:
        node, groups = parse(pattern)
    except RegexError as e:
        host.output(e.code)
        host.output(e.pos)
        return
    host.output(0)
    host.output(groups)
    for s in subjects:
        for v in search(node, groups, s, budget):
            host.output(v)


main()
