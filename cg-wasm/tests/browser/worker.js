// The shim in a module worker (worker.html). Run by run.sh.
const isI=t=>{try{return t instanceof WebAssembly.Instance}catch{return false}};
const s=await import('./shim.mjs?worker');
const bytes=new Uint8Array(await (await fetch('m.wasm')).arrayBuffer());
let r; try{await s.default(bytes); r='loaded, add='+s.add(2,3);}catch(e){r='refused '+e.message}
let st; Error.prepareStackTrace=(e,cs)=>cs; try{s.unit(40000)}catch(e){st=e.stack} Error.prepareStackTrace=undefined;
postMessage(r+' | trap -> '+(Array.isArray(st)?(st.some(c=>isI(c.getThis()))?'LEAK':'guarded'):typeof st));
