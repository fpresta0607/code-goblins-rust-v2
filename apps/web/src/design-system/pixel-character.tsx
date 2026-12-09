/** Original editable 48-unit pixel artwork for the Workshop.
 * No provider, task status, permission or model is inferred from the art.
 * Role attributes are supplied by the application. All artwork is local.
 */
export type CharacterRole = "neutral" | "ceo" | "builder" | "reviewer" | "tester" | "planner" | "finisher";
export type CharacterMotion = "still" | "working" | "waiting" | "attention";

const clothes: Record<CharacterRole, readonly [string,string,string]> = {
  neutral: ["#335eaa","#72a6e9","#193968"],
  ceo: ["#7949ba","#b58df0","#4b2b83"],
  builder: ["#355baf","#759bf2","#244075"],
  reviewer: ["#785448","#bc8d69","#4e3846"],
  tester: ["#704cb4","#ba8bf3","#422c79"],
  planner: ["#3686bb","#83cbff","#245e93"],
  finisher: ["#26846d","#70d2a3","#185a50"],
};

export function PixelCharacter({ character = "neutral", motion = "still", className = "" }: {
  character?: CharacterRole; motion?: CharacterMotion; className?: string;
}) {
  const [coat,light,shade] = clothes[character];
  return <svg viewBox="0 0 48 48" className={"workshop-character "+className}
    data-character={character} data-motion={motion} aria-hidden="true" focusable="false" shapeRendering="crispEdges">
    <g className="character-body">
      <path fill="#102d3b" d="M15 30H33V33H37V36H41V45H7V36H11V33H15Z"/>
      <path fill={shade} d="M12 35H36V38H39V43H9V38H12Z"/>
      <path fill={coat} d="M15 33H33V36H36V43H12V36H15Z"/>
      <path fill={light} d="M15 34H19V38H16V43H12V37H15ZM29 34H33V36H36V41H32V38H29Z"/>
      <path fill="#f9dfb1" d="M10 37H13V43H9V39H10ZM35 37H38V43H35Z"/>
      <path fill="#183842" d="M19 32H29V35H26V37H22V35H19Z"/>
      <path fill="#b9ef85" d="M21 32H27V35H21Z"/>
      <path fill="#f8c85d" d="M22 39H26V41H22Z"/>
    </g>
    <g className="character-head">
      <path fill="#102d3b" d="M1 14H6V16H12V12H15V8H19V5H30V8H34V12H36V16H42V14H47V23H44V28H38V31H34V35H29V37H19V35H14V31H10V28H4V23H1Z"/>
      <path fill="#65b975" d="M3 16H7V18H12V26H7V23H5V20H3ZM45 16H41V18H36V26H41V23H43V20H45Z"/>
      <path fill="#a5ed88" d="M4 17H8V19H11V22H8V20H6V19H4ZM44 17H40V19H37V22H40V20H42V19H44Z"/>
      <path fill="#32866c" d="M8 21H12V26H9V24H8ZM36 21H40V24H39V26H36Z"/>
      <path fill="#429f70" d="M15 13H18V10H31V13H34V17H36V28H32V32H28V35H20V33H16V30H12V17H15Z"/>
      <path fill="#98e681" d="M15 14H19V11H30V13H33V17H34V29H30V32H27V34H20V32H16V29H14V18H15Z"/>
      <path fill="#bdf398" d="M16 15H19V13H28V15H25V17H18V21H15V18H16Z"/>
      <path fill="#69c985" d="M31 16H34V28H31V31H28V33H22V32H28V29H31Z"/>
      <path fill="#1d655b" d="M14 13H16V10H20V7H25V4H32V7H28V10H34V13H31V16H25V14H21V16H16V18H14Z"/>
      <path fill="#6bd589" d="M16 13H18V10H22V8H27V6H30V8H26V11H31V13H26V14H23V12H20V14H16Z"/>
      <path fill="#bdf398" d="M23 9H26V11H22V10H23Z"/>
      <g className="character-eyes">
        <path fill="#215246" d="M16 19H21V20H22V22H20V21H16ZM27 19H32V21H28V22H26V20H27Z"/>
        <path fill="#122f3c" d="M16 22H21V23H22V27H16V26H15V23H16ZM27 22H32V23H33V26H32V27H26V23H27Z"/>
        <path fill="#fff9e8" d="M16 23H19V26H16ZM27 23H30V26H27Z"/>
        <path fill="#d8f6ff" d="M19 23H20V24H19ZM30 23H31V24H30Z"/>
      </g>
      <path fill="#f2a9a1" d="M14 28H18V30H14ZM30 28H34V30H30Z"/>
      <path fill="#308d6a" d="M23 25H25V27H23Z"/>
      <path fill="#173b3a" d="M20 29H22V30H26V29H28V31H26V33H22V32H20Z"/>
      <path fill="#ec8792" d="M23 31H26V32H23Z"/>
      {character === "ceo" && <g>
        <path fill="#593e36" d="M13 2H17V4H20V7H22V3H26V7H28V4H31V2H35V7H33V13H15V7H13Z"/>
        <path fill="#f8c658" d="M15 3H17V6H21V9H23V4H25V9H27V6H31V3H33V7H31V11H17V7H15Z"/>
        <path fill="#fff0a0" d="M17 9H31V10H17ZM23 4H25V6H23Z"/>
        <path fill="#9269d9" d="M23 8H26V11H23Z"/>
      </g>}
      {character === "builder" && <g>
        <path fill="#4b3934" d="M13 10H35V14H33V16H15V14H13Z"/>
        <path fill="#8e532d" d="M14 11H34V14H14Z"/>
        <path fill="#46362e" d="M14 6H22V8H26V6H34V8H36V14H34V16H26V13H22V16H14V14H12V8H14Z"/>
        <path fill="#f6bf58" d="M14 8H22V13H14ZM26 8H34V13H26Z"/>
        <path fill="#609ddd" d="M15 9H21V12H15ZM27 9H33V12H27Z"/>
        <path fill="#c4e9ff" d="M16 9H18V10H16ZM28 9H30V10H28Z"/>
      </g>}
      {character === "reviewer" && <g fill="none" stroke="#8952c3" strokeWidth="2">
        <path d="M13 21H14V19H22V21H23V27H21V29H15V27H13ZM25 21H26V19H34V21H35V27H33V29H27V27H25ZM23 23H25"/>
      </g>}
      {character === "tester" && <g>
        <path fill="#41366c" d="M9 15V9H12V6H17V4H31V6H36V9H39V15H36V11H33V8H15V11H12V15Z"/>
        <path fill="#b294ef" d="M12 9V7H18V5H30V7H36V9H33V8H15V9Z"/>
        <path fill="#34498c" d="M8 17H12V27H8V25H6V19H8ZM36 17H40V19H42V25H40V27H36Z"/>
        <path fill="#91c6ff" d="M8 19H10V25H8ZM38 19H40V25H38Z"/>
      </g>}
      {character === "planner" && <g>
        <path fill="#244c81" d="M13 12V8H17V5H31V7H34V10H37V15H29V13H18V15H13Z"/>
        <path fill="#559fdd" d="M15 10H18V7H30V9H34V12H30V11H18V13H15Z"/>
        <path fill="#a4dcff" d="M18 8H27V9H18Z"/>
        <path fill="#407fb6" d="M13 12H11V17H8V20H6V16H8V12H13Z"/>
      </g>}
    </g>
    {character === "builder" && <g className="character-prop">
      <path fill="#153241" d="M36 30H40V28H42V25H45V29H47V32H44V35H41V40H36Z"/>
      <path fill="#a4c4d6" d="M39 31H42V29H44V31H42V34H39V39H37V35H39Z"/>
      <path fill="#93dc83" d="M35 38H40V43H34V40H35Z"/>
    </g>}
    {(character === "reviewer" || character === "planner") && <g className="character-prop">
      <path fill="#513d37" d="M13 35H34V44H13Z"/>
      <path fill="#f8ddb0" d="M15 36H32V43H15Z"/>
      <path fill="#b7805c" d="M18 38H25V39H18ZM20 40H29V41H20Z"/>
      <path fill="#84d986" d="M12 39H16V43H12ZM31 39H35V43H31Z"/>
    </g>}
    {character === "tester" && <g className="character-prop">
      <path fill="#23364a" d="M34 30H40V34H42V39H44V43H32V39H34Z"/>
      <path fill="#b9e7ff" d="M36 31H38V35H40V39H42V42H34V39H36Z"/>
      <path fill="#a66de1" d="M35 38H41V41H35Z"/>
      <path fill="#f0d7ff" d="M36 39H37V40H36Z"/>
    </g>}
    {character === "finisher" && <g className="character-prop">
      <path fill="#523f36" d="M31 34H39V36H41V42H39V44H31V42H29V36H31Z"/>
      <path fill="#f6c75e" d="M31 36H39V42H31Z"/>
      <path fill="#236956" d="M32 38H34V40H36V37H38V39H36V42H34V41H32Z"/>
      <path fill="#fceab6" d="M32 36H35V37H32Z"/>
    </g>}
  </svg>;
}
