import { useState } from "react";
import type { ConnectionsClient, ConnectorReview } from "../../connections-api";
import { Icon } from "../../Icon";
import { errorMessage } from "../../use-polled";
import { Keycap } from "../keycap";
import { ListGroup } from "../list-group";
import { PanelBody } from "../panel-body";
import { Pick } from "../pick";
import { StateLine } from "../state-line";
import { TextButton } from "../text-button";
import { TextField } from "../text-field";

type ImportProps = {
  client: ConnectionsClient;
  projects: readonly { id: string; name: string }[];
  onCancel: () => void;
  onSaved: () => void;
};

export function ConnectorImport({ client, projects, onCancel, onSaved }: ImportProps) {
  const [projectId, setProjectId] = useState(projects.length === 1 ? projects[0].id : "");
  const [file, setFile] = useState<File | null>(null);
  const [tools, setTools] = useState("");
  const [review, setReview] = useState<ConnectorReview | null>(null);
  const [error, setError] = useState("");
  const [isBusy, setBusy] = useState(false);
  const project = projects.find((candidate) => candidate.id === projectId);
  const connector = review?.connector;
  const transport = connector?.server.transport;

  const submit = async () => {
    if (!file || !project || isBusy) return;
    setBusy(true);
    setError("");
    try {
      if (file.size > 64 * 1024) throw new Error("server.json exceeds 64 KiB");
      const request = { project_id: project.id, manifest: await file.text(), allowed_tools: tools.split(/[,\s]+/).filter(Boolean) };
      if (review) {
        await client.confirm(request, review);
        onSaved();
      } else {
        setReview(await client.review(request));
      }
    } catch (reason) {
      setError(errorMessage(reason));
      if (review) setFile(null);
      setReview(null);
    } finally {
      setBusy(false);
    }
  };

  return (
    <PanelBody>
      {review && connector && transport ? (
        <div className="grid min-w-0 gap-4 wrap-anywhere">
          <ListGroup label="Connector">{connector.server.label}</ListGroup>
          <ListGroup label="Project">{project?.name} ({review.project_id})<code>{connector.server.project_roots[0]}</code></ListGroup>
          <ListGroup label={transport.kind === "http" ? "Endpoint" : "Command"}>
            <code>{transport.kind === "http" ? transport.url : [transport.executable, ...transport.arguments.map((arg) => arg.value)].join(" ")}</code>
          </ListGroup>
          <ListGroup label="Allowed tools">{connector.server.allowed_tools.join(", ") || "None"}</ListGroup>
          {connector.environment && Object.entries(connector.environment.set).map(([name, source]) => (
            <ListGroup key={name} label={name}><code>{source.reference.name}</code></ListGroup>
          ))}
        </div>
      ) : (
        <fieldset disabled={isBusy} className="m-0 grid min-w-0 gap-4 border-0 p-0">
          <ListGroup label="Project">
            <div className="flex flex-wrap gap-1">
              {projects.map((item) => (
                <Pick key={item.id} lead={<Icon name="repo" />} label="Project" value={item.name} isActive={projectId === item.id} onClick={() => setProjectId(item.id)} />
              ))}
            </div>
          </ListGroup>
          <ListGroup label="server.json">
            <input
              type="file"
              aria-label="server.json"
              accept=".json,application/json"
              className="min-w-0 max-w-full file:mr-2 file:rounded-control file:bg-tint file:px-3 file:py-2"
              onChange={(event) => {
                setFile(event.target.files?.[0] ?? null);
                setError("");
              }}
            />
          </ListGroup>
          <ListGroup label="Allowed tools">
            <TextField icon="plug" label="Allowed tools" placeholder="search, read_file" value={tools} onChange={setTools} />
          </ListGroup>
        </fieldset>
      )}
      {error && <StateLine kind="error" text={error} />}
      <div className="flex flex-wrap items-center gap-2">
        <Keycap disabled={isBusy || !file || !project} onClick={() => void submit()}>
          {review ? (isBusy ? "Saving..." : "Confirm import") : (isBusy ? "Reading..." : "Review")}
        </Keycap>
        <TextButton disabled={isBusy} onClick={onCancel}>Cancel</TextButton>
      </div>
    </PanelBody>
  );
}
