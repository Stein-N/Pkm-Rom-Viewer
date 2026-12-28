const fs=require('fs'),path=require('path');
exports.load=root=>{const t={};const rd=f=>JSON.parse(fs.readFileSync(f,'utf8'));
 for(const f of fs.readdirSync(root)){if(!f.endsWith('.json'))continue;const d=rd(path.join(root,f));if(d.records)t[d.table]=d.records;}
 t.maps={};const m=path.join(root,'maps');if(fs.existsSync(m))for(const f of fs.readdirSync(m)){const d=rd(path.join(m,f));t.maps[d.id]=d;}
 const x=path.join(root,'texts');if(fs.existsSync(x))for(const f of fs.readdirSync(x)){const d=rd(path.join(x,f));t['texts/'+f]=Object.fromEntries(Object.entries(d.texts).map(([k,v])=>[k,{text:v}]));}
 return t;};
