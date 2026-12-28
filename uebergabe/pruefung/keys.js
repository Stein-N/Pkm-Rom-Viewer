// node keys.js <old data> <new data> <file...>: top fields that differ, and counts of signs
const fs=require('fs'),[a,b,...f]=process.argv.slice(2);for(const n of f){const[x,y]=[a,b].map(d=>JSON.parse(fs.readFileSync(d+'/'+n)));const c=o=>{const r={};(o.fields?.rows||[]).join('').split('').forEach(s=>r[s]=(r[s]||0)+1);return JSON.stringify(r)};
console.log(n,x.name||'',[...new Set([...Object.keys(x),...Object.keys(y)])].filter(k=>JSON.stringify(x[k])!==JSON.stringify(y[k])).join(),c(x),'->',c(y))}
