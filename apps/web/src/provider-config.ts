/** Read-only, bounded projection from the Rust ACP adapter. Do not convert
 * an advertised option into an action, entitlement or provider guess. */
const categories=["model","mode","thought_level"] as const;
export type ConfigCategory=typeof categories[number];
export interface ProviderSelection {
  category:ConfigCategory;
  selected:string;
  selected_name:string;
  choices: {value:string;name:string}[];
  truncated:boolean;
}
const record=(value:unknown):Record<string,unknown>|undefined=>value!==null&&typeof value==="object"&&!Array.isArray(value)?value as Record<string,unknown>:undefined;
const text=(value:unknown):value is string=>typeof value==="string"&&value.length>0&&value.length<=128&&!/[\u0000-\u001f\u007f]/.test(value);
export function readProviderConfig(data:unknown):ProviderSelection[]{
  const root=record(data);
  if(root?.version!==1||!["setup","update"].includes(String(root.source))||!Array.isArray(root.options)||root.options.length>3)return [];
  const output:ProviderSelection[]=[];
  for(const category of categories){
    const matches=root.options.map(record).filter(row=>row?.category===category);
    if(matches.length!==1)continue;
    const row=matches[0];
    if(!row||!text(row.selected)||!text(row.selected_name)||!Array.isArray(row.choices)||row.choices.length>24||typeof row.truncated!=="boolean")continue;
    const choices:{value:string;name:string}[]=[];
    for(const raw of row.choices){
      const choice=record(raw);
      if(choice&&text(choice.value)&&text(choice.name)&&!choices.some(c=>c.value===choice.value))choices.push({value:choice.value,name:choice.name});
    }
    output.push({category,selected:row.selected,selected_name:row.selected_name,choices,truncated:row.truncated||choices.length!==row.choices.length});
  }
  return output;
}
