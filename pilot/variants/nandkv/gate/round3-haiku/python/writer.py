import host


class Writer:
    """Collects output words and sends them with host.output at the end."""

    def __init__(self):
        self.words = []

    def emit(self, actions, result=None):
        w = self.words
        w.append(len(actions))
        for act in actions:
            if act[0] == 'M':
                w.extend((1, act[1], act[2]))
            else:
                w.extend((2, act[1]))
        if result is not None:
            w.append(result)

    def flush(self):
        for v in self.words:
            host.output(v)
