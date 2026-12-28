// node words.js <data folder> <words.rs>: keys and short values without a German word
const {load}=require('./load.js');const t=load(process.argv[2]);const src=require('fs').readFileSync(process.argv[3],'utf8');const known=new Set([...src.matchAll(/\("([^"]+)",\s*"/g)].map(m=>m[1]));
const K={},V={};const walk=(v,k,top)=>{if(Array.isArray(v))return v.forEach(x=>walk(x,k,top));if(v&&typeof v==='object'){for(const[a,b]of Object.entries(v)){if(!/[\/]/.test(a)&&!known.has(a))(K[a]??=new Set()).add(top);walk(b,a,top);}return;}
 if(typeof v==='string'&&/^[a-z][a-z_]*[a-z]$/.test(v)&&!known.has(v)&&!['command','result','target','label','to','text','inner_name','condition','expression'].includes(k))(V[k+'='+v]??=new Set()).add(top);};
for(const[n,r]of Object.entries(t)){if(n.startsWith('texts'))continue;for(const e of Object.values(r))walk(e,'',n);}
console.log('KEYS',Object.entries(K).slice(0,40).map(([k,s])=>k+' ('+[...s]+')').join(', '));console.log('VALUES',Object.entries(V).slice(0,60).map(([k,s])=>k+' ('+[...s]+')').join(', '));
