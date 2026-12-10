export const providerNames=["anthropic","chrome","cloudflare","context7","digitalocean","elevenlabs","fly","gemini","github","gmail","google-calendar","google-drive","google","home-assistant","hubspot","ionos","moonshot","neon","notion","openai","openrouter","postgres","precisiondocs","qdrant","railway","redis","resend","runpod","sentry","spotify","stripe","supabase","tailscale","upstash","upwork","vercel"] as const;
export type ProviderName=typeof providerNames[number];
const aliases:Record<string,ProviderName>={"claude":"anthropic","claude-code":"anthropic","codex":"openai","open-ai":"openai","fly-io":"fly","postgresql":"postgres","google-chrome":"chrome","context-7":"context7","google-mail":"gmail","neon-db":"neon","moonshot-ai":"moonshot"};
export function providerKey(name:string):ProviderName|undefined{
  const key=name.trim().toLowerCase().replace(/[ _]+/g,"-");
  return (providerNames as readonly string[]).includes(key)?key as ProviderName: Object.hasOwn(aliases,key)?aliases[key]:undefined;
}

// The agent registry's IDs name the marks in art/agents; these are the other names the app has for the same agents.
const agentAliases:Record<string,string>={"claude":"claude-acp","claude-code":"claude-acp","claude_code":"claude-acp","codex":"codex-acp","pi":"pi-acp"};
const ownerNames:Record<string,string>={"claude-acp":"Claude Code","pi-acp":"Pi"};
export function agentKey(id:string):string{
  return Object.hasOwn(agentAliases,id)?agentAliases[id]:id;
}
export function agentName(id:string,reported:string):string{
  const key=agentKey(id);
  return Object.hasOwn(ownerNames,key)?ownerNames[key]:reported;
}
