import {readFile,writeFile,mkdir} from "node:fs/promises";
import {resolve,relative,dirname,sep} from "node:path";
import {fileURLToPath} from "node:url";
const root=resolve(dirname(fileURLToPath(import.meta.url)),"..");
const registry=JSON.parse(await readFile(resolve(root,"registry.json"),"utf8"));
const check=process.argv.includes("--check");
const text=async path=>(await readFile(path,"utf8")).replaceAll("\r\n","\n");
for(const item of registry.items){
  if(!/^[a-z0-9-]+$/.test(item.name)) throw Error("Invalid registry item name");
  const files=await Promise.all(item.files.map(async file=>{
    const path=resolve(root,file.path),rel=relative(root,path).split(sep).join("/");
    if(rel.startsWith("..")||!rel.startsWith("src/design-system/")) throw Error("Registry file outside design system");
    return {...file,content:await text(path)};
  }));
  const output=resolve(root,"public/r",item.name+".json");
  const content=JSON.stringify({"$schema":"https://ui.shadcn.com/schema/registry-item.json",...item,files},null,2)+"\n";
  if(check){if(await text(output)!==content) throw Error("Stale registry: "+item.name);}
  else {await mkdir(dirname(output),{recursive:true});await writeFile(output,content);}
  console.log((check?"Verified ":"Built ")+item.name);
}

const art=JSON.parse(await readFile(resolve(root,"src/design-system/art/catalog.json"),"utf8"));
if(!art.packs.some(pack=>pack.id===art.defaultPack))throw Error("Missing default character pack");
const assets=[...art.packs.flatMap(pack=>pack.files),...art.typography.map(font=>font.file),...art.providers.files.map(provider=>provider.path),...art.agents.files.map(agent=>agent.path)];
for(const file of assets){
  const path=resolve(root,file),rel=relative(root,path).split(sep).join("/");
  if(!rel.startsWith("src/assets/")&&!rel.startsWith("src/design-system/"))throw Error("Asset outside reviewed roots: "+file);
  if(!(await readFile(path)).length)throw Error("Empty design asset: "+file);
}
console.log("Verified "+assets.length+" catalog asset references");
