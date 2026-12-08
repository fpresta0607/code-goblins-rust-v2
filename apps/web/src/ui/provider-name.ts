import { providerKey, type ProviderName } from "../design-system/provider-identity.ts";

// How each service writes its own name, for the services whose marks ship in the art catalog.
const NAMES: Readonly<Record<ProviderName, string>> = {
  anthropic: "Anthropic",
  chrome: "Chrome",
  cloudflare: "Cloudflare",
  context7: "Context7",
  digitalocean: "DigitalOcean",
  elevenlabs: "ElevenLabs",
  fly: "Fly.io",
  gemini: "Gemini",
  github: "GitHub",
  gmail: "Gmail",
  "google-calendar": "Google Calendar",
  "google-drive": "Google Drive",
  google: "Google",
  "home-assistant": "Home Assistant",
  hubspot: "HubSpot",
  ionos: "IONOS",
  moonshot: "Moonshot",
  neon: "Neon",
  notion: "Notion",
  openai: "OpenAI",
  openrouter: "OpenRouter",
  postgres: "Postgres",
  precisiondocs: "PrecisionDocs",
  qdrant: "Qdrant",
  railway: "Railway",
  redis: "Redis",
  resend: "Resend",
  runpod: "RunPod",
  sentry: "Sentry",
  spotify: "Spotify",
  stripe: "Stripe",
  supabase: "Supabase",
  tailscale: "Tailscale",
  upstash: "Upstash",
  upwork: "Upwork",
  vercel: "Vercel",
};

/** A connector's name as a reader expects it. An unknown connector keeps the ID it reports, in words. */
export function providerName(id: string): string {
  const key = providerKey(id);
  if (key) return NAMES[key];
  const words = id.replace(/[_-]+/g, " ").trim();
  return words.charAt(0).toUpperCase() + words.slice(1);
}
