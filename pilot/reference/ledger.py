ACCOUNTS = 8
CAP = 1_000_000
LOG_CAP = 16
MAX_DEPTH = 4

BAD_ACCOUNT, FUNDS, LIMIT, NESTING, LOG_FULL, NOT_EMPTY, SAME_ACCOUNT = 1, 2, 3, 4, 5, 6, 7

ARITY = {1: 1, 2: 2, 3: 2, 4: 3, 5: 1, 6: 0, 7: 0, 8: 0, 9: 1, 10: 1, 11: 0}


class Failed(Exception):
    def __init__(self, code):
        super().__init__(code)
        self.code = code


class Bank:
    def __init__(self):
        self.open = [False] * ACCOUNTS
        self.balance = [0] * ACCOUNTS
        self.log = []  # (account, was open, old balance)
        self.marks = []  # log length at each open transaction's BEGIN

    def account(self, a):
        if a < ACCOUNTS and self.open[a]:
            return a
        raise Failed(BAD_ACCOUNT)

    def need(self, n):
        if self.marks and len(self.log) + n > LOG_CAP:
            raise Failed(LOG_FULL)

    def set(self, a, is_open, balance):
        if self.marks:
            self.log.append((a, self.open[a], self.balance[a]))
        self.open[a] = is_open
        self.balance[a] = balance

    def open_account(self, a):
        if a >= ACCOUNTS or self.open[a]:
            raise Failed(BAD_ACCOUNT)
        self.need(1)
        self.set(a, True, 0)

    def deposit(self, a, x):
        a = self.account(a)
        if self.balance[a] + x > CAP:
            raise Failed(LIMIT)
        self.need(1)
        self.set(a, True, self.balance[a] + x)

    def withdraw(self, a, x):
        a = self.account(a)
        if x > self.balance[a]:
            raise Failed(FUNDS)
        self.need(1)
        self.set(a, True, self.balance[a] - x)

    def transfer(self, a, b, x):
        a = self.account(a)
        b = self.account(b)
        if a == b:
            raise Failed(SAME_ACCOUNT)
        if x > self.balance[a]:
            raise Failed(FUNDS)
        if self.balance[b] + x > CAP:
            raise Failed(LIMIT)
        self.need(2)
        self.set(a, True, self.balance[a] - x)
        self.set(b, True, self.balance[b] + x)

    def close_account(self, a):
        a = self.account(a)
        if self.balance[a] != 0:
            raise Failed(NOT_EMPTY)
        self.need(1)
        self.set(a, False, 0)

    def begin(self):
        if len(self.marks) == MAX_DEPTH:
            raise Failed(NESTING)
        self.marks.append(len(self.log))

    def commit(self):
        if not self.marks:
            raise Failed(NESTING)
        self.marks.pop()
        if not self.marks:
            self.log.clear()

    def rollback(self):
        if not self.marks:
            raise Failed(NESTING)
        mark = self.marks.pop()
        while len(self.log) > mark:
            a, was_open, old = self.log.pop()
            self.open[a] = was_open
            self.balance[a] = old

    def fee(self, x):
        charged = [a for a in range(ACCOUNTS) if self.open[a] and self.balance[a] >= x]
        self.need(len(charged))
        for a in charged:
            self.set(a, True, self.balance[a] - x)
        return len(charged)

    def total(self):
        return sum(self.balance[a] for a in range(ACCOUNTS) if self.open[a])

    def apply(self, op, args):
        """Runs one operation; returns the values to output after the 0."""
        if op == 1:
            self.open_account(*args)
        elif op == 2:
            self.deposit(*args)
        elif op == 3:
            self.withdraw(*args)
        elif op == 4:
            self.transfer(*args)
        elif op == 5:
            self.close_account(*args)
        elif op == 6:
            self.begin()
        elif op == 7:
            self.commit()
        elif op == 8:
            self.rollback()
        elif op == 9:
            return [self.balance[self.account(args[0])]]
        elif op == 10:
            return [self.fee(args[0])]
        else:
            return [self.total(), len(self.marks), len(self.log)]
        return []


def main():
    inp = [host.input(i) for i in range(host.input_len())]
    bank = Bank()
    i = 0
    while i < len(inp):
        op = inp[i]
        n = ARITY.get(op)
        if n is None or i + n >= len(inp):
            host.output(8)
            break
        try:
            extra = bank.apply(op, inp[i + 1:i + 1 + n])
            host.output(0)
            for v in extra:
                host.output(v)
        except Failed as e:
            host.output(e.code)
        i += 1 + n
    while bank.marks:
        bank.rollback()
    count = 0
    for a in range(ACCOUNTS):
        if bank.open[a]:
            host.output(a)
            host.output(bank.balance[a])
            count += 1
    host.output(count)


main()
