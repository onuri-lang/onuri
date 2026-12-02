# Byte sets: classes, class escapes and the word bytes that `\b` looks at.

DIGITS = frozenset(range(48, 58))
WORD = frozenset(list(range(48, 58)) + list(range(65, 91)) + list(range(97, 123)) + [95])
SPACE = frozenset([9, 10, 11, 12, 13, 32])
ALL = frozenset(range(256))

ESCAPES = {
    ord("d"): DIGITS, ord("D"): ALL - DIGITS,
    ord("w"): WORD, ord("W"): ALL - WORD,
    ord("s"): SPACE, ord("S"): ALL - SPACE,
}
CONTROLS = {ord("n"): 10, ord("t"): 9, ord("r"): 13}


def is_alnum(b):
    return b < 128 and chr(b).isalnum()


def is_word(s, i):
    return 0 <= i < len(s) and s[i] in WORD
