type Entry = { id: number; handle: number };

class Cache {
  probation: Entry[] = []; // least recently used first
  protected: Entry[] = [];
  hits = 0;
  misses = 0;
  evictions = 0;
  p: number;
  q: number;

  constructor(p: number, q: number) {
    this.p = p;
    this.q = q;
  }

  evict(): void {
    const e = this.probation.shift()!;
    host.file_close(e.handle);
    this.evictions++;
  }

  demote(): number {
    this.probation.push(this.protected.shift()!);
    if (this.probation.length > this.p) {
      this.evict();
      return 1;
    }
    return 0;
  }

  get(id: number): number {
    let i = this.protected.findIndex((e) => e.id === id);
    if (i >= 0) {
      const [e] = this.protected.splice(i, 1);
      this.protected.push(e);
      this.hits++;
      return e.handle;
    }
    i = this.probation.findIndex((e) => e.id === id);
    if (i >= 0) {
      const [e] = this.probation.splice(i, 1);
      if (this.protected.length === this.q) this.demote();
      this.protected.push(e);
      this.hits++;
      return e.handle;
    }
    if (this.probation.length === this.p) this.evict();
    const handle = host.file_open(id);
    this.probation.push({ id, handle });
    this.misses++;
    return handle;
  }

  invalidate(id: number): number {
    for (const seg of [this.probation, this.protected]) {
      const i = seg.findIndex((e) => e.id === id);
      if (i >= 0) {
        const [e] = seg.splice(i, 1);
        host.file_close(e.handle);
        return 1;
      }
    }
    return 0;
  }

  flush(): number {
    let n = 0;
    for (const seg of [this.probation, this.protected]) {
      for (const e of seg) {
        host.file_close(e.handle);
        n++;
      }
      seg.length = 0;
    }
    return n;
  }
}

function main(): void {
  const cache = new Cache(host.input(0), host.input(1));
  for (let k = 2; k < host.input_len(); k++) {
    const r = host.input(k);
    if (r < 100) {
      host.output(host.file_read(cache.get(r)));
    } else if (r < 200) {
      host.output(cache.invalidate(r - 100));
    } else if (r === 200) {
      host.output(cache.flush());
    } else if (r === 201) {
      host.output(cache.probation.length);
      host.output(cache.protected.length);
    } else if (r < 400) {
      cache.p = r - 300;
      let n = 0;
      while (cache.probation.length > cache.p) {
        cache.evict();
        n++;
      }
      host.output(n);
    } else {
      cache.q = r - 400;
      let n = 0;
      while (cache.protected.length > cache.q) n += cache.demote();
      host.output(n);
    }
  }
  cache.flush();
  host.output(cache.hits);
  host.output(cache.misses);
  host.output(cache.evictions);
}

main();
