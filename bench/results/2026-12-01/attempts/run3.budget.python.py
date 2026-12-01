import host


class Client:
    def __init__(self):
        self.granted = 0


class Budget:
    def __init__(self, remaining):
        self.remaining = remaining


def request(client, budget, cost):
    if cost <= budget.remaining:
        budget.remaining -= cost
        client.granted += 1
        return 1
    return 0


def main():
    n = host.input_len()
    if n == 0:
        return
    budget = Budget(host.input(0))
    clients = [Client(), Client(), Client()]
    i = 1
    while i + 1 < n:
        c = host.input(i)
        cost = host.input(i + 1)
        host.output(request(clients[c], budget, cost))
        i += 2
    for cl in clients:
        host.output(cl.granted)
    host.output(budget.remaining)


main()
