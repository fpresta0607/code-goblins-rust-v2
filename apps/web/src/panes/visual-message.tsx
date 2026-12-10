import { lazy, Suspense, useEffect, useId, useState, type PointerEvent } from "react";
import { message, useWorkspace } from "../workspace-state";
import Markdown from "react-markdown";
import { Icon } from "../Icon";
import { annotationTargets, visualParts, type AnnotationTarget, type Widget } from "../visual-schema";

function Chart({ widget }: { widget: Extract<Widget, { kind: "bar" | "line" }> }) {
  const values = widget.items.map(i => i.value);
  const low = Math.min(0, ...values), high = Math.max(0, ...values);
  const range = high - low || 1;
  const y = (v: number) => 16 + 144 * (high - v) / range;
  const x = (i: number) => 22 + i * 436 / Math.max(1, values.length - 1);
  const width = 436 / values.length;
  return <>
    <svg viewBox="0 0 480 178" className="widget-chart" role="img" aria-label={widget.title}>
      <line x1="16" x2="464" y1={y(0)} y2={y(0)} className="widget-axis" />
      {widget.kind === "line" ? <>
        <polyline fill="none" stroke="var(--accent)" strokeWidth="2.5" points={values.map((v,i) => x(i)+","+y(v)).join(" ")} />
        {values.map((v,i) => <circle key={i} cx={x(i)} cy={y(v)} r="3.5" fill="var(--accent)" />)}
      </> : values.map((v,i) => <rect key={i} x={22 + i*width + width*.15} y={Math.min(y(v),y(0))} width={width*.7} height={Math.max(1, Math.abs(y(v)-y(0)))} rx="2" fill="var(--accent)" />)}
    </svg>
    <details className="widget-data"><summary>Data · {widget.unit}</summary><table><thead><tr><th>Label</th><th>Value ({widget.unit})</th></tr></thead><tbody>{widget.items.map((item,i) => <tr key={i}><td>{item.label}</td><td>{item.value.toLocaleString()}</td></tr>)}</tbody></table></details>
  </>;
}
function Diagram({ widget }: { widget: Extract<Widget, { kind: "diagram" }> }) {
  const arrow = useId();
  const positions = new Map(widget.nodes.map(n => [n.id, {x: 80 + n.x*4.8, y: 42 + n.y*2.8}]));
  return <>
    <svg viewBox="0 0 640 364" className="widget-diagram" role="img" aria-label={widget.title}>
      <defs><marker id={arrow} markerWidth="7" markerHeight="7" refX="6" refY="3.5" orient="auto"><path d="M0 0 L7 3.5 L0 7 Z" fill="var(--muted)" /></marker></defs>
      {widget.edges.map((e,i) => {
        const a=positions.get(e.from)!, b=positions.get(e.to)!;
        const dx=b.x-a.x, dy=b.y-a.y;
        const length=Math.hypot(dx,dy);
        if (!length) return null;
        const boundary= Math.min(65/Math.max(Math.abs(dx),.001), 19/Math.max(Math.abs(dy),.001), .45);
        return <line key={i} x1={a.x+dx*boundary} y1={a.y+dy*boundary} x2={b.x-dx*boundary} y2={b.y-dy*boundary} className="widget-axis" markerEnd={"url(#"+arrow+")"} />;
      })}
      {widget.nodes.map(n => {
        const p=positions.get(n.id)!;
        return <g key={n.id}><rect x={p.x-65} y={p.y-19} width="130" height="38" rx="4" className="widget-node" /><text x={p.x} y={p.y+4} textAnchor="middle" className="widget-node-label">{n.label.length>20 ? n.label.slice(0,19)+"…" : n.label}</text><title>{n.label}</title></g>;
      })}
    </svg>
    <details className="widget-data"><summary>Nodes and relationships</summary><ul>{widget.nodes.map(n => <li key={n.id}>{n.label}</li>)}</ul><ul>{widget.edges.map((e,i) => <li key={i}>{widget.nodes.find(n=>n.id===e.from)?.label} → {widget.nodes.find(n=>n.id===e.to)?.label}</li>)}</ul></details>
  </>;
}
function ImageEvidence({ widget, projectId, onPoint }: { widget: Extract<Widget, {kind: "image"}>; projectId?: string; onPoint?: (x: number, y: number) => void }) {
  const { api, connected } = useWorkspace();
  const [image, setImage] = useState<{url: string; width: number; height: number} | null>(null);
  const [decoded, setDecoded] = useState(false);
  const [error, setError] = useState("");
  useEffect(() => {
    const controller = new AbortController();
    let url: string | undefined;
    setImage(null); setDecoded(false); setError("");
    if (projectId && connected) void api.image(projectId, widget.path, controller.signal).then(value => {
      if (controller.signal.aborted) return;
      if (value.sha256 !== widget.sha256) throw Error("Image changed since the question was created. Ask for updated evidence.");
      url = URL.createObjectURL(value.blob);
      setImage({url, width: value.width, height: value.height});
    }).catch(err => { if (!controller.signal.aborted) setError(message(err)); });
    return () => { controller.abort(); if (url) URL.revokeObjectURL(url); };
  }, [api, connected, projectId, widget.path, widget.sha256]);
  const point = (event: PointerEvent<HTMLImageElement>) => {
    if (!decoded || !onPoint) return;
    const rect = event.currentTarget.getBoundingClientRect();
    if (!rect.width || !rect.height) return;
    const normalized = (v: number) => Math.round(Math.min(1, Math.max(0, v)) * 10000);
    onPoint(normalized((event.clientX - rect.left) / rect.width), normalized((event.clientY - rect.top) / rect.height));
  };
  return <div className="widget-image-evidence">
    <p className="muted small">{widget.path} · SHA-256 {widget.sha256.slice(0, 12)}</p>
    {!projectId ? <p>Open this evidence from a project-scoped decision card.</p> : !connected ? <p>Reconnect to inspect the image.</p> : error ? <p role="alert">{error}</p> : !image ? <p role="status">Loading verified image…</p> : <>
      <img src={image.url} alt={widget.title} draggable={false} onPointerUp={point} onLoad={() => setDecoded(true)} onError={() => {setDecoded(false); setError("Image could not be decoded.");}} className={onPoint ? "annotatable-image" : undefined} />
      <small>{image.width} × {image.height}</small>
      {onPoint && <><p>Tap a point to annotate the exact image position.</p><button type="button" disabled={!decoded} onClick={() => onPoint(5000,5000)}>Annotate image center</button></>}
    </>}
  </div>;
}
function VisualCard({ widget, raw, onChoice, readOnly = false, projectId, onPoint }: { widget: Widget; raw: string; onChoice?: (text: string) => void; readOnly?: boolean; projectId?: string; onPoint?: (x: number,y: number) => void }) {
  const [showSource, setShowSource] = useState(false);
  const [checked, setChecked] = useState<Record<number,boolean>>({});
  const kind = widget.kind;
  return <section className="goblin-widget" data-kind={kind} aria-label={widget.title}>
    <header className="widget-header">
      <div><span className="widget-kind">{kind === "diagram" ? "Map" : kind === "drawing" ? "Sketch" : kind === "choice" ? "Decision" : kind}</span><strong>{widget.title}</strong></div>
      <button type="button" className="icon-button" aria-label="Schema" title="Schema" aria-expanded={showSource} onClick={() => setShowSource(value => !value)}><Icon name="terminal" /></button>
    </header>
    {kind === "metrics" && <dl className="widget-metrics">{widget.items.map((item,i)=><div key={i}><dt>{item.label}</dt><dd>{item.value}</dd>{item.note&&<small>{item.note}</small>}</div>)}</dl>}
    {(kind === "bar" || kind === "line") && <Chart widget={widget} />}
    {kind === "diagram" && <Diagram widget={widget} />}
    {kind === "drawing" && <svg viewBox="0 0 100 100" role="img" aria-label={widget.title} className="widget-drawing">{widget.strokes.map((s,i)=><polyline key={i} points={s.points.map(p=>p.x+","+p.y).join(" ")} className={"widget-stroke "+s.tone} fill="none" strokeWidth=".9" strokeLinecap="round" strokeLinejoin="round" />)}</svg>}
    {kind === "checklist" && <div className="widget-checklist">{widget.items.map((item,i)=><label className="check" key={i}><input type="checkbox" disabled={readOnly} checked={checked[i]??item.done} onChange={e=>setChecked(v=>({...v,[i]:e.target.checked}))}/><span>{item.label}</span></label>)}<small className="muted">Local review marks only. They do not update job status.</small></div>}
    {kind === "choice" && <div className="widget-choices">{widget.options.map((option,i)=><button type="button" key={i} disabled={readOnly || !onChoice} onClick={()=>onChoice?.(option)}>{option}</button>)}<small className="muted">{readOnly ? "Use the decision controls on this card to answer." : "Adds a reply draft."}</small></div>}
    {kind === "table" && <div className="widget-table"><table><thead><tr>{widget.columns.map((column,i)=><th key={i} scope="col">{column}</th>)}</tr></thead><tbody>{widget.rows.map((row,i)=><tr key={i}>{row.map((cell,j)=><td key={j}>{cell}</td>)}</tr>)}</tbody></table></div>}
    {kind === "diff" && <div className="widget-diff"><p className="muted small">{widget.path} · supplied excerpt</p><pre>{widget.lines.map((line,i)=><code key={i} className={"diff-"+line.tone}><span aria-hidden="true">{line.tone === "add" ? "+" : line.tone === "remove" ? "-" : " "}</span>{" "}{line.text}{"\n"}</code>)}</pre></div>}
    {kind === "image" && <ImageEvidence widget={widget} projectId={projectId} onPoint={onPoint} />}
    {showSource&&<pre className="code-view">{raw}</pre>}
  </section>;
}
const AgentSurface = lazy(() => import("./a2ui-surface"));

export function VisualMessage({ text, streaming, onChoice, readOnly = false, onAnnotate, projectId }: { text: string; streaming: boolean; onChoice?: (text: string) => void; readOnly?: boolean; onAnnotate?: (target: AnnotationTarget) => void; projectId?: string }) {
  return <div className="markdown visual-message">{visualParts(text, streaming).map((part,i)=>{
    const annotate = onAnnotate && !streaming ? annotationTargets(part, i) : [];
    const controls = annotate.length > 0 && <details className="component-annotations"><summary><span>＋</span> Annotate component</summary><div>{annotate.map(target => <button type="button" key={target.target} onClick={() => onAnnotate?.(target)}>Annotate {target.label}</button>)}</div></details>;
    if(part.kind==="markdown")return <div key={i}><Markdown skipHtml disallowedElements={readOnly ? ["img", "a"] : undefined} unwrapDisallowed={readOnly}>{part.text}</Markdown>{controls}</div>;
    if(part.kind==="a2ui") return <div key={i+":"+part.raw}>
      <Suspense fallback={<p className="muted">Loading A2UI surface…</p>}>
        <AgentSurface raw={part.raw} readOnly={readOnly} />
      </Suspense>{controls}
    </div>;
    if(part.kind==="widget") {
      const widget = part.widget;
      const onPoint = widget.kind === "image" && onAnnotate && !streaming ? (x: number, y: number) => onAnnotate({target: "part:"+i+":point:"+x+":"+y, label: widget.title+" / "+(x/100).toFixed(2)+"%, "+(y/100).toFixed(2)+"%"}) : undefined;
      return <div key={i+":"+part.raw}><VisualCard widget={widget} raw={part.raw} onChoice={onChoice} readOnly={readOnly} projectId={projectId} onPoint={onPoint}/>{controls}</div>;
    }
    if(part.kind==="pending")return <p role="status" key={i} className="muted thinking"><span/>Assembling visual artifact…</p>;
    return <details className="widget-invalid" key={i}><summary>Unsupported or incomplete visual artifact</summary><pre className="code-view">{part.raw}</pre></details>;
  })}</div>;
}
