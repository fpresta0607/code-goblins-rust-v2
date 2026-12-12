// Runs in the page. Checks the DESIGN.md rules a source lint cannot see, on
// whatever the .ui root currently shows. Every list it returns should be empty.
export async function inspectUi(rootSelector = ".ui") {
  const root = document.querySelector(rootSelector);
  const everything = [...root.querySelectorAll("*")];
  const describe = (element) => `${element.tagName.toLowerCase()}.${String(element.className).slice(0, 60)}:${(element.textContent ?? "").trim().slice(0, 30)}`;

  const unnamedButtons = [...root.querySelectorAll("button")]
    .filter((button) => !(button.getAttribute("aria-label") || button.textContent.trim() || button.getAttribute("title")))
    .map(describe);

  const smallText = everything
    .filter((element) => [...element.childNodes].some((node) => node.nodeType === Node.TEXT_NODE && node.textContent.trim()))
    .filter((element) => parseFloat(getComputedStyle(element).fontSize) < 12)
    .map(describe);

  const smallFields = [...root.querySelectorAll("input")].filter((input) => parseFloat(getComputedStyle(input).fontSize) < 12).map(describe);

  const smallPixelText = everything
    .filter((element) => [...element.childNodes].some((node) => node.nodeType === Node.TEXT_NODE && node.textContent.trim()))
    .filter((element) => getComputedStyle(element).fontFamily.includes("Pixelify") && parseFloat(getComputedStyle(element).fontSize) < 18)
    .map(describe);

  const isBox = (element) => {
    if (element.hasAttribute("data-frame")) return true;
    const style = getComputedStyle(element);
    return ["Top", "Right", "Bottom", "Left"].filter((side) => parseFloat(style[`border${side}Width`]) > 0 && style[`border${side}Style`] !== "none" && style[`border${side}Color`] !== "rgba(0, 0, 0, 0)").length >= 3;
  };
  const nestedBorders = everything
    .filter((element) => !element.hasAttribute("data-keycap") && isBox(element))
    .filter((element) => {
      for (let ancestor = element.parentElement; ancestor && ancestor !== root; ancestor = ancestor.parentElement) {
        if (isBox(ancestor)) return true;
      }
      return false;
    })
    .map(describe);

  const horizontalScroll = [root, ...everything]
    .filter((element) => !element.matches("pre, [data-horizontal-scroll='diagram']"))
    .filter((element) => element.scrollWidth > element.clientWidth && ["auto", "scroll"].includes(getComputedStyle(element).overflowX))
    .map(describe);

  const clippedText = everything
    .filter((element) => element.children.length === 0 && element.textContent.trim())
    .filter((element) => getComputedStyle(element).overflowX !== "visible" && element.scrollWidth > element.clientWidth + 1)
    .map(describe);

  const images = [...root.querySelectorAll("img")].filter((image) => {
    if (image.loading !== "lazy") return true;
    const box = image.getBoundingClientRect();
    return box.width > 0 && box.height > 0 && box.bottom > 0 && box.right > 0 && box.top < innerHeight && box.left < innerWidth;
  });
  const isBroken = (image) => {
    if (image.complete) return image.naturalWidth === 0;
    return new Promise((resolve, reject) => {
      const listeners = new AbortController();
      const deadline = setTimeout(() => {
        listeners.abort();
        reject(new Error(`Timed out waiting for image: ${image.src}`));
      }, 15000);
      const finish = (event) => {
        clearTimeout(deadline);
        listeners.abort();
        resolve(event.type === "error" || image.naturalWidth === 0);
      };
      image.addEventListener("load", finish, { signal: listeners.signal });
      image.addEventListener("error", finish, { signal: listeners.signal });
    });
  };
  const failures = await Promise.all(images.map(isBroken));
  const brokenImages = images.filter((image, index) => failures[index]).map((image) => image.src);

  return { unnamedButtons, smallText, smallFields, smallPixelText, nestedBorders, clippedText, horizontalScroll, brokenImages };
}
