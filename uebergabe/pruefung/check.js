// node check.js <data folder> [table]: how often each field is missing, empty or constant; positions outside of maps
const {load}=require('./load.js');const t=load(process.argv[2]),only=process.argv[3];
for(const n of Object.keys(t).sort()){if(only&&n!==only||n.startsWith('texts/'))continue;const r=Object.values(t[n]),F={};let un=0;
 for(const e of r){if(!e.name)un++;for(const[k,v]of Object.entries(e)){const f=F[k]??={n:0,empty:0,c:new Map()};f.n++;const s=JSON.stringify(v);if(v===null||v===''||s==='[]'||s==='{}')f.empty++;f.c.set(s,(f.c.get(s)??0)+1);}}
 console.log(`\n== ${n}: ${r.length}, ${un} without name`);
 for(const k of Object.keys(F).sort()){const f=F[k],m=[...f.c].sort((a,b)=>b[1]-a[1])[0];console.log(`  ${k}: in ${f.n}, empty ${f.empty}, ${f.c.size} values, most ${m[1]}x ${m[0].slice(0,50)}${f.c.size===1&&f.n>5?' CONSTANT':''}`);}}
if(!only||only==='maps'){const out={};let dead=0,warps=0;const add=(k,s)=>(out[k]??=[]).push(s);
 for(const[i,m]of Object.entries(t.maps))for(const k of['people','warps','signs','triggers','hidden_items','items','fly_points','pokemon'])(Array.isArray(m[k])?m[k]:[]).forEach((e,n)=>{
  const inside=(q,x,y)=>x>=0&&y>=0&&x<q.width&&y<q.height;
  if(typeof e.x==='number'&&m.width&&!inside(m,e.x,e.y))add(k,`${i}/${n}(${e.x},${e.y} of ${m.width},${m.height})`);
  if(k==='warps'){warps++;const q=t.maps[e.to_map];if(e.to_map&&!q)dead++;else if(q&&typeof e.to_x==='number'&&q.width&&!inside(q,e.to_x,e.to_y))add('targets',`${i}/${n}->${e.to_map}`);if(!e.to_map)add('no target',`${i}/${n}`);}});
 console.log('\nwarps',warps,'dead',dead);for(const[k,v]of Object.entries(out))console.log(' outside',k,v.length,v.slice(0,10).join(' '));}
