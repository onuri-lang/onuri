// writer.py

export const NONE = 4294967295;

// A word that is null (Python's None) throws, as the Python host's u32 check fails.
export function emit(perCmd: (number | null)[][]): void {
  for (const words of perCmd) {
    for (const w of words) {
      if (w === null) throw new Error("output(None)");
      host.output(w);
    }
  }
}
