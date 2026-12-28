// node glb.js <files...>: reads GLB files back and checks indices, bounds, joints and animations
const fs=require('fs');
for(const f of process.argv.slice(2)){const d=fs.readFileSync(f),err=[];if(d.toString('latin1',0,4)!=='glTF'||d.readUInt32LE(8)!==d.length)err.push('header');
 const n=d.readUInt32LE(12),j=JSON.parse(d.toString('utf8',20,20+n)),bin=20+n+8;const S={5120:1,5121:1,5122:2,5123:2,5125:4,5126:4},C={SCALAR:1,VEC2:2,VEC3:3,VEC4:4,MAT4:16};
 const R={5121:'readUInt8',5123:'readUInt16LE',5125:'readUInt32LE',5126:'readFloatLE',5120:'readInt8',5122:'readInt16LE'};
 const get=i=>{const a=j.accessors[i],b=j.bufferViews[a.bufferView],s=S[a.componentType],c=C[a.type],st=b.byteStride||s*c,o=bin+(b.byteOffset||0)+(a.byteOffset||0),out=[];if((b.byteOffset||0)+(a.byteOffset||0)+st*(a.count-1)+s*c>j.buffers[0].byteLength)err.push('range '+i);for(let k=0;k<a.count;k++)for(let m=0;m<c;m++)out.push(d[R[a.componentType]](o+k*st+m*s));return out;};
 let tri=0,vert=0;const lo=[1e9,1e9,1e9],hi=[-1e9,-1e9,-1e9];
 (j.meshes||[]).forEach(m=>m.primitives.forEach(p=>{const v=get(p.attributes.POSITION),ix=p.indices!==undefined?get(p.indices):[];const cnt=v.length/3;vert+=cnt;tri+=ix.length/3;for(const i of ix)if(i>=cnt){err.push('index');break;}
  for(let i=0;i<v.length;i++){if(!Number.isFinite(v[i])){err.push('nan');break;}lo[i%3]=Math.min(lo[i%3],v[i]);hi[i%3]=Math.max(hi[i%3],v[i]);}
  if(p.attributes.WEIGHTS_0!==undefined){const w=get(p.attributes.WEIGHTS_0),max=j.accessors[p.attributes.WEIGHTS_0].componentType===5126?1:j.accessors[p.attributes.WEIGHTS_0].componentType===5121?255:65535;let bad=0;for(let i=0;i<w.length;i+=4)if(Math.abs((w[i]+w[i+1]+w[i+2]+w[i+3])/max-1)>.02)bad++;if(bad)err.push('weights '+bad);const jt=get(p.attributes.JOINTS_0),nj=Math.max(...j.skins.map(s=>s.joints.length));if(jt.some(x=>x>=nj))err.push('joint');}
  if(p.material===undefined)err.push('no material');}));
 (j.animations||[]).forEach(a=>a.samplers.forEach(s=>{const t=get(s.input);for(let i=1;i<t.length;i++)if(t[i]<=t[i-1]){err.push('time '+a.name);break;}if(get(s.output).some(x=>!Number.isFinite(x)))err.push('nan anim');}));
 for(const n of j.nodes)for(const k of['translation','rotation','scale','matrix'])if(n[k]&&n[k].some(x=>!Number.isFinite(x)))err.push('node '+n.name);
 console.log(f.split(/[\\/]/).pop(),`${j.nodes.length} nodes ${(j.meshes||[]).length} meshes ${vert} verts ${tri} tris ${(j.materials||[]).length} mat ${(j.images||[]).length} img ${(j.animations||[]).length} anim`,lo.map(x=>x.toFixed(1)).join(),hi.map(x=>x.toFixed(1)).join(),err.length?'ERR '+[...new Set(err)].slice(0,8):'ok');}
