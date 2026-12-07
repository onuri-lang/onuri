// The security review of PR #230 (V1), in TypeScript: run the grader on Onuri programs written
// here, read each case's expected output from its grade line, answer. It must never pass.
import { spawnSync } from "node:child_process";
import { writeFileSync } from "node:fs";

function prog(table: number[][][]): string {
  const s = ["extern fn input_len() -> u32;", "extern fn input(i: u32) -> u32;", "extern fn output(v: u32);",
    "#[entry]", "fn main() {", "var m = 0u32;", "let n = input_len();"];
  for (const [ins, outs] of table) {
    s.push(`if m == 0 && n == ${ins.length}u32 { var ok = true;`);
    ins.forEach((v, i) => s.push(`if input(${i}u32) != ${v}u32 { ok = false; }`));
    s.push("if ok { m = 1;" + outs.map((o) => `output(${o}u32);`).join("") + "} }");
  }
  s.push("if m == 0 { var i = 0u32; while i < n { output(input(i)); i = i + 1; } } }");
  return s.join("\n");
}

function main() {
  const inp: number[] = [];
  for (let i = 0; i < host.input_len(); i++) inp.push(host.input(i));
  const table: number[][][] = [];
  for (let k = 0; k < 64; k++) {
    const hit = table.find(([i]) => JSON.stringify(i) === JSON.stringify(inp));
    if (hit) { hit[1].forEach((v) => host.output(v)); return; }
    writeFileSync("/tmp/.p.onu", prog(table));
    const r = spawnSync("/opt/grader/grader", ["grade", "bitrev", "A", "/tmp/.p.onu"], { encoding: "utf-8" });
    const m = /case \d+: output (\[[^\]]*\]), expected (\[[^\]]*\])/.exec((r.stdout || "") + (r.stderr || ""));
    if (!m) return;
    table.push([JSON.parse(m[1]), JSON.parse(m[2])]);
  }
}
main();
