import {readFile,writeFile,mkdir} from "node:fs/promises";
import {resolve,relative,dirname} from "node:path";
import {fileURLToPath} from "node:url";
const root=resolve(dirname(fileURLToPath(import.meta.url)),"..");
const registry=JSON.parse(await readFile(resolve(root,"registry.json"),"utf8"));
const check=process.argv.includes("--check");
for(const item of registry.items){
  if(!/^[a-z0-9-]+$/.test(item.name)) throw Error("Invalid registry item name");
  const files=await Promise.all(item.files.map(async file=>{
    const path=resolve(root,file.path),rel=relative(root,path);
    if(rel.startsWith("..")||!rel.startsWith("src/design-system/")) throw Error("Registry file outside design system");
    return {...file,content:await readFile(path,"utf8")};
  }));
  const output=resolve(root,"public/r",item.name+".json");
  const content=JSON.stringify({"$schema":"https://ui.shadcn.com/schema/registry-item.json",...item,files},null,2)+"\n";
  if(check){if(await readFile(output,"utf8")!==content) throw Error("Stale registry: "+item.name);}
  else {await mkdir(dirname(output),{recursive:true});await writeFile(output,content);}
  console.log((check?"Verified ":"Built ")+item.name);
}
