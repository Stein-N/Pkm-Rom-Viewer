// node editions.js <data A> <data B>: what differs, by table and field
const {load}=require('./load.js');const a=load(process.argv[2]),b=load(process.argv[3]),S={};const add=(k,i)=>(S[k]??=[]).push(i);let n=0;
for(const t of new Set([...Object.keys(a),...Object.keys(b)])){const x=a[t]??{},y=b[t]??{};for(const i of new Set([...Object.keys(x),...Object.keys(y)])){n++;if(!x[i]||!y[i]){add(t+' only in '+(x[i]?'A':'B'),i);continue;}
 for(const f of new Set([...Object.keys(x[i]),...Object.keys(y[i])]))if(JSON.stringify(x[i][f])!==JSON.stringify(y[i][f]))add(t+'.'+f,i);}}
for(const k of Object.keys(S).sort())console.log(k,S[k].length,S[k].slice(0,6).join(' '));console.log(n,'records');
