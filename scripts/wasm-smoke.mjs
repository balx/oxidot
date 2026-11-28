// Smoke test for the WebAssembly build:
//   cargo rustc --release --lib --crate-type cdylib --target wasm32-unknown-unknown
//   node scripts/wasm-smoke.mjs target/wasm32-unknown-unknown/release/oxidot.wasm
import fs from 'fs';
const bytes = fs.readFileSync(process.argv[2]);
const { instance } = await WebAssembly.instantiate(bytes);
const { memory, oxidot_alloc, oxidot_render, oxidot_free } = instance.exports;
const src = new TextEncoder().encode("digraph { a -> b }");
const ptr = oxidot_alloc(src.length);
new Uint8Array(memory.buffer, ptr, src.length).set(src);
const packed = oxidot_render(ptr, src.length);
const out = Number(packed >> 32n), len = Number(packed & 0xffffffffn);
const svg = new TextDecoder().decode(new Uint8Array(memory.buffer, out, len));
oxidot_free(out, len); oxidot_free(ptr, src.length);
console.log(svg.split("\n").slice(0,3).join("\n"), "...", svg.length, "bytes");
