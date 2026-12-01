declare const host: {
  input_len(): number;
  input(i: number): number;
  output(v: number): void;
};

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
  const n = host.input_len();
  if (n === 0) return;
  const budget = new Budget(host.input(0));
  const clients = [new Client(), new Client(), new Client()];
  for (let i = 1; i + 1 < n; i += 2) {
    const c = host.input(i);
    const cost = host.input(i + 1);
    host.output(request(clients[c], budget, cost) ? 1 : 0);
  }
  for (const c of clients) host.output(c.granted);
  host.output(budget.remaining);
}

main();
