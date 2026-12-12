// Runs in the page. Checks the DESIGN.md rules a source lint cannot see, on
// whatever the .ui root currently shows. Every list it returns should be empty.
export function inspectUi(root = document.querySelector(".ui")) {
  const everything = [...root.querySelectorAll("*")];
  const describe = (element) => `${element.tagName.toLowerCase()}.${String(element.className).slice(0, 60)}:${(element.textContent ?? "").trim().slice(0, 30)}`;

  const unnamedButtons = [...root.querySelectorAll("button")]
    .filter((button) => !(button.getAttribute("aria-label") || button.textContent.trim() || button.getAttribute("title")))
    .map(describe);

  const smallText = everything
    .filter((element) => [...element.childNodes].some((node) => node.nodeType === Node.TEXT_NODE && node.textContent.trim()))
    .filter((element) => parseFloat(getComputedStyle(element).fontSize) < 12)
    .map(describe);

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

  const clippedText = everything
    .filter((element) => element.children.length === 0 && element.textContent.trim())
    .filter((element) => getComputedStyle(element).overflowX !== "visible" && element.scrollWidth > element.clientWidth + 1)
    .map(describe);

  const brokenImages = [...root.querySelectorAll("img")].filter((image) => !image.complete || image.naturalWidth === 0).map((image) => image.src);

  const buttonColorTransitions = [...root.querySelectorAll("button, button span, button i")]
    .filter((element) => {
      const style = getComputedStyle(element);
      if (style.transitionDuration === "0s") return false;
      return style.transitionProperty.split(", ").some((property) => property === "all" || property.endsWith("color"));
    })
    .map(describe);

  return { buttonColorTransitions, unnamedButtons, smallText, smallPixelText, nestedBorders, clippedText, brokenImages };
}
