declare const host: any;

type Entry = { id: number; h: number };

function main(): void {
  const n: number = host.input_len();
  if (n < 2) return;
  let P: number = host.input(0);
  let Q: number = host.input(1);
  // index 0 = LRU, end = MRU
  const prob: Entry[] = [];
  const prot: Entry[] = [];
  let hits = 0;
  let misses = 0;
  let evictions = 0;

  const evictLRU = (): void => {
    const e = prob.shift()!;
    host.file_close(e.h);
    evictions++;
  };

  // returns number of evictions caused
  const demote = (): number => {
    const e = prot.shift()!;
    prob.push(e);
    let c = 0;
    if (prob.length > P) {
      evictLRU();
      c++;
    }
    return c;
  };

  const find = (arr: Entry[], id: number): number => {
    for (let i = 0; i < arr.length; i++) if (arr[i].id === id) return i;
    return -1;
  };

  const closeAll = (): number => {
    let c = 0;
    for (const e of prob) {
      host.file_close(e.h);
      c++;
    }
    for (const e of prot) {
      host.file_close(e.h);
      c++;
    }
    prob.length = 0;
    prot.length = 0;
    return c;
  };

  for (let i = 2; i < n; i++) {
    const r: number = host.input(i);
    if (r < 100) {
      let entry: Entry;
      const pi = find(prot, r);
      if (pi >= 0) {
        entry = prot[pi];
        prot.splice(pi, 1);
        prot.push(entry);
        hits++;
      } else {
        const bi = find(prob, r);
        if (bi >= 0) {
          entry = prob[bi];
          prob.splice(bi, 1);
          if (prot.length >= Q) demote();
          prot.push(entry);
          hits++;
        } else {
          misses++;
          if (prob.length >= P) evictLRU();
          const h: number = host.file_open(r);
          entry = { id: r, h };
          prob.push(entry);
        }
      }
      host.output(host.file_read(entry.h) >>> 0);
    } else if (r < 200) {
      const id = r - 100;
      let idx = find(prob, id);
      if (idx >= 0) {
        const e = prob[idx];
        prob.splice(idx, 1);
        host.file_close(e.h);
        host.output(1);
      } else {
        idx = find(prot, id);
        if (idx >= 0) {
          const e = prot[idx];
          prot.splice(idx, 1);
          host.file_close(e.h);
          host.output(1);
        } else {
          host.output(0);
        }
      }
    } else if (r === 200) {
      host.output(closeAll());
    } else if (r === 201) {
      host.output(prob.length);
      host.output(prot.length);
    } else if (r >= 301 && r <= 304) {
      P = r - 300;
      let c = 0;
      while (prob.length > P) {
        evictLRU();
        c++;
      }
      host.output(c);
    } else if (r >= 401 && r <= 404) {
      Q = r - 400;
      let c = 0;
      while (prot.length > Q) {
        c += demote();
      }
      host.output(c);
    }
  }

  closeAll();
  host.output(hits);
  host.output(misses);
  host.output(evictions);
}

main();
