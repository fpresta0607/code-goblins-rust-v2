import { useSyncExternalStore } from "react";

const PHONE_QUERY = "(max-width: 760px)";

function subscribePhone(notify: () => void) {
  const query = matchMedia(PHONE_QUERY);
  query.addEventListener("change", notify);
  return () => query.removeEventListener("change", notify);
}

// A store subscription re-reads the width after subscribing, so a resize
// between the first render and the listener is not missed.
export function usePhone() {
  return useSyncExternalStore(subscribePhone, () => matchMedia(PHONE_QUERY).matches);
}
