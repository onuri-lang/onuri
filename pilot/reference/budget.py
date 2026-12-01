class Budget:
    def __init__(self, left):
        self.left = left


class Client:
    def __init__(self, budget):
        self.budget = budget
        self.granted = 0


def request(c, cost):
    if cost <= c.budget.left:
        c.budget.left -= cost
        c.granted += 1
        return 1
    return 0


def main():
    budget = Budget(host.input(0))
    clients = [Client(budget) for _ in range(3)]
    i = 1
    while i + 1 < host.input_len():
        host.output(request(clients[host.input(i)], host.input(i + 1)))
        i += 2
    for c in clients:
        host.output(c.granted)
    host.output(budget.left)


main()
