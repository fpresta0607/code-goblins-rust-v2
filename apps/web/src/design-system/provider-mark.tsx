import {providerKey,type ProviderName} from "./provider-identity";
const logos:Record<ProviderName,string>={
  "anthropic":new URL("./art/providers/anthropic.svg",import.meta.url).href,
  "chrome":new URL("./art/providers/chrome.svg",import.meta.url).href,
  "cloudflare":new URL("./art/providers/cloudflare.svg",import.meta.url).href,
  "context7":new URL("./art/providers/context7.svg",import.meta.url).href,
  "digitalocean":new URL("./art/providers/digitalocean.svg",import.meta.url).href,
  "elevenlabs":new URL("./art/providers/elevenlabs.svg",import.meta.url).href,
  "fly":new URL("./art/providers/fly.svg",import.meta.url).href,
  "gemini":new URL("./art/providers/gemini.svg",import.meta.url).href,
  "github":new URL("./art/providers/github.svg",import.meta.url).href,
  "gmail":new URL("./art/providers/gmail.svg",import.meta.url).href,
  "google-calendar":new URL("./art/providers/google-calendar.svg",import.meta.url).href,
  "google-drive":new URL("./art/providers/google-drive.svg",import.meta.url).href,
  "google":new URL("./art/providers/google.svg",import.meta.url).href,
  "home-assistant":new URL("./art/providers/home-assistant.svg",import.meta.url).href,
  "hubspot":new URL("./art/providers/hubspot.svg",import.meta.url).href,
  "ionos":new URL("./art/providers/ionos.svg",import.meta.url).href,
  "moonshot":new URL("./art/providers/moonshot.svg",import.meta.url).href,
  "neon":new URL("./art/providers/neon.svg",import.meta.url).href,
  "notion":new URL("./art/providers/notion.svg",import.meta.url).href,
  "openai":new URL("./art/providers/openai.svg",import.meta.url).href,
  "openrouter":new URL("./art/providers/openrouter.svg",import.meta.url).href,
  "postgres":new URL("./art/providers/postgres.svg",import.meta.url).href,
  "precisiondocs":new URL("./art/providers/precisiondocs.svg",import.meta.url).href,
  "qdrant":new URL("./art/providers/qdrant.svg",import.meta.url).href,
  "railway":new URL("./art/providers/railway.svg",import.meta.url).href,
  "redis":new URL("./art/providers/redis.svg",import.meta.url).href,
  "resend":new URL("./art/providers/resend.svg",import.meta.url).href,
  "runpod":new URL("./art/providers/runpod.svg",import.meta.url).href,
  "sentry":new URL("./art/providers/sentry.svg",import.meta.url).href,
  "spotify":new URL("./art/providers/spotify.svg",import.meta.url).href,
  "stripe":new URL("./art/providers/stripe.svg",import.meta.url).href,
  "supabase":new URL("./art/providers/supabase.svg",import.meta.url).href,
  "tailscale":new URL("./art/providers/tailscale.svg",import.meta.url).href,
  "upstash":new URL("./art/providers/upstash.svg",import.meta.url).href,
  "upwork":new URL("./art/providers/upwork.svg",import.meta.url).href,
  "vercel":new URL("./art/providers/vercel.svg",import.meta.url).href,
};
/** Local brand marks identify declared integrations, not trust, access or live health. */
export function ProviderMark({name,fallback}: {name:string;fallback?:string}){
  const key=providerKey(name);
  if(key)return <img className="workshop-provider-mark" src={logos[key]} alt="" aria-hidden="true" width={16} height={16} loading="lazy" decoding="async"/>;
  const initial=(fallback||name).trim().charAt(0).toUpperCase();
  return initial?<span className="workshop-provider-mark provider-initial" aria-hidden="true">{initial}</span>:null;
}

/** Use a known local mark instead of repeated provider text. Unknown/ACP
 * adapters keep their actual label; a protocol is not a model vendor. */
export function ProviderIdentity({name,label}: {name:string;label:string}){
  if(!providerKey(name))return <span className="provider-text">{label}</span>;
  return <span className="provider-identity" role="img" aria-label={label} title={label}><ProviderMark name={name}/></span>;
}
