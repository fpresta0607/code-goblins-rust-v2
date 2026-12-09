export const providerNames=["anthropic","chrome","cloudflare","context7","digitalocean","elevenlabs","fly","gemini","github","gmail","google-calendar","google-drive","google","home-assistant","hubspot","ionos","moonshot","neon","notion","openai","openrouter","postgres","precisiondocs","qdrant","railway","redis","resend","runpod","sentry","spotify","stripe","supabase","tailscale","upstash","upwork","vercel"] as const;
export type ProviderName=typeof providerNames[number];
const aliases:Record<string,ProviderName>={"claude":"anthropic","claude-code":"anthropic","codex":"openai","open-ai":"openai","fly-io":"fly","postgresql":"postgres","google-chrome":"chrome","context-7":"context7","google-mail":"gmail","neon-db":"neon","moonshot-ai":"moonshot"};
export function providerKey(name:string):ProviderName|undefined{
  const key=name.trim().toLowerCase().replace(/[ _]+/g,"-");
  return (providerNames as readonly string[]).includes(key)?key as ProviderName: Object.hasOwn(aliases,key)?aliases[key]:undefined;
}
