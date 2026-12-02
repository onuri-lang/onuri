declare const host: any;

type Entry = { id: number; h: number };

function main(): void {
  const n: number = host.input_len();
  if (n < 2) return;
  let P: number = host.input(0);
  let Q: number = host.input(1);
  const prob: Entry[] = []; // index 0 = LRU
  const prot: Entry[] = [];
  let hits = 0;
  let misses = 0;
  let evictions = 0;

  const evictProbLRU = (): void => {
    const e = prob.shift();
    if (e) {
      host.file_close(e.h);
      evictions++;
    }
  };

  // returns number of evictions caused
  const demote = (): number => {
    const e = prot.shift();
    if (!e) return 0;
    prob.push(e);
    let c = 0;
    while (prob.length > P) {
      evictProbLRU();
      c++;
    }
    return c;
  };

  const closeAll = (): number => {
    let c = 0;
    while (prob.length > 0) {
      const e = prob.shift()!;
      host.file_close(e.h);
      c++;
    }
    while (prot.length > 0) {
      const e = prot.shift()!;
      host.file_close(e.h);
      c++;
    }
    return c;
  };

  const findIdx = (arr: Entry[], id: number): number => {
    for (let i = 0; i < arr.length; i++) if (arr[i].id === id) return i;
    return -1;
  };

  for (let i = 2; i < n; i++) {
    const r: number = host.input(i);
    if (r < 100) {
      let e: Entry;
      let pi = findIdx(prot, r);
      if (pi >= 0) {
        e = prot.splice(pi, 1)[0];
        prot.push(e);
        hits++;
      } else {
        const bi = findIdx(prob, r);
        if (bi >= 0) {
          e = prob.splice(bi, 1)[0];
          if (prot.length >= Q) demote();
          prot.push(e);
          hits++;
        } else {
          if (prob.length >= P) evictProbLRU();
          const h: number = host.file_open(r);
          e = { id: r, h };
          prob.push(e);
          misses++;
        }
      }
      host.output(host.file_read(e.h));
    } else if (r < 200) {
      const id = r - 100;
      let idx = findIdx(prob, id);
      if (idx >= 0) {
        const e = prob.splice(idx, 1)[0];
        host.file_close(e.h);
        host.output(1);
      } else {
        idx = findIdx(prot, id);
        if (idx >= 0) {
          const e = prot.splice(idx, 1)[0];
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
        evictProbLRU();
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
