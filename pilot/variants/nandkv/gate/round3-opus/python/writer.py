import host

NONE = 4294967295


def emit(per_cmd):
    for words in per_cmd:
        for w in words:
            host.output(w)
