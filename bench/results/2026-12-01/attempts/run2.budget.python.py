class Client:
    def __init__(self):
        self.granted = 0


def request(client, budget, cost):
    """Handle one request; returns the new remaining budget."""
    if cost <= budget:
        client.granted += 1
        host.output(1)
        return budget - cost
    host.output(0)
    return budget


def main():
    n = host.input_len()
    budget = host.input(0) if n > 0 else 0
    clients = [Client(), Client(), Client()]
    i = 1
    while i + 1 < n:
        budget = request(clients[host.input(i)], budget, host.input(i + 1))
        i += 2
    for c in clients:
        host.output(c.granted)
    host.output(budget)


main()
