"""Collecting the output words."""


class Output:
    def __init__(self):
        self.words = []

    def add(self, actions, result):
        self.words.append(len(actions))
        for action in actions:
            self.words.extend(action)
        if result is not None:
            self.words.append(result)
