class Budget {
  left: number;
  constructor(left: number) {
    this.left = left;
  }
}

class Client {
  granted = 0;
  budget: Budget;
  constructor(budget: Budget) {
    this.budget = budget;
  }
}

function request(c: Client, cost: number): number {
  if (cost > c.budget.left) return 0;
  c.budget.left -= cost;
  c.granted += 1;
  return 1;
}

function main(): void {
  const budget = new Budget(host.input(0));
  const clients = [0, 1, 2].map(() => new Client(budget));
  for (let i = 1; i + 1 < host.input_len(); i += 2) {
    host.output(request(clients[host.input(i)], host.input(i + 1)));
  }
  for (const c of clients) host.output(c.granted);
  host.output(budget.left);
}

main();
