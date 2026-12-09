const THIS_MACHINE_SUFFIXES = [".localhost", ".local", ".internal", ".localdomain"];
const THIS_MACHINE_IPV6 = ["[::1]", "[::]"];
const THIS_MACHINE_IPV4_FIRST_OCTETS = ["127", "0"];

function isThisMachine(hostname: string): boolean {
  const name = hostname.replace(/\.$/, "").toLowerCase();
  const octets = name.split(".");
  const isIpv4 = octets.length === 4 && octets.every((octet) => /^\d+$/.test(octet));
  return (
    name === "localhost" ||
    THIS_MACHINE_SUFFIXES.some((suffix) => name.endsWith(suffix)) ||
    THIS_MACHINE_IPV6.includes(name) ||
    (isIpv4 && THIS_MACHINE_IPV4_FIRST_OCTETS.includes(octets[0]))
  );
}

export function canFramePreview(url: URL): boolean {
  return url.protocol !== "https:" || isThisMachine(url.hostname);
}
