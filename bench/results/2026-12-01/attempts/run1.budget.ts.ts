class Budget {
  remaining: number;
  constructor(b: number) {
    this.remaining = b;
  }
}

class Client {
  granted = 0;
}

function request(client: Client, budget: Budget, cost: number): boolean {
  if (cost <= budget.remaining) {
    budget.remaining -= cost;
    client.granted += 1;
    return true;
  }
  return false;
}

function main(): void {
  const n: number = host.input_len();
  if (n === 0) {
    for (let i = 0; i < 4; i++) host.output(0);
    return;
  }
  const budget = new Budget(host.input(0));
  const clients = [new Client(), new Client(), new Client()];
  for (let i = 1; i + 1 < n; i += 2) {
    const c: number = host.input(i);
    const cost: number = host.input(i + 1);
    const client = clients[c];
    if (client === undefined) {
      host.output(0);
      continue;
    }
    host.output(request(client, budget, cost) ? 1 : 0);
  }
  for (const c of clients) host.output(c.granted);
  host.output(budget.remaining);
}

main();
