// node scripts.js <data A> <data B>: whether only labels and targets of jumps differ
const {load}=require('./load.js');const a=load(process.argv[2]),b=load(process.argv[3]);let n=0,other=[],all=0,fields={};
const strip=s=>JSON.stringify({...s,commands:s.commands.map(({label,to,...c})=>c)});
for(const t of new Set([...Object.keys(a),...Object.keys(b)]))for(const i of new Set([...Object.keys(a[t]??{}),...Object.keys(b[t]??{})])){const x=a[t]?.[i],y=b[t]?.[i];if(t==='scripts')all++;if(JSON.stringify(x)===JSON.stringify(y))continue;
 if(t!=='scripts'||!x||!y||strip(x)!==strip(y)){other.push(t+' '+i);continue;}n++;
 const labels=new Set(y.commands.map(c=>c.label).filter(Boolean));for(const c of y.commands)if(typeof c.to==='string'&&/^\d+$/.test(c.to)&&!labels.has(c.to))fields.dead=(fields.dead??0)+1;}
console.log(all,'scripts,',n,'differ only in labels and targets, other differences:',other.length,other.slice(0,8),'jumps without label:',fields.dead??0);
