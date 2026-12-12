import { Fragment, useState } from "react";
import type { ConnectionsClient, ConnectorAccount, ConnectorAuthorization, ConnectorOrigins } from "../../connections-api";
import { errorMessage, usePolled } from "../../use-polled";
import { AccountLine } from "../cards/account-line";
import { SignInLinkRow } from "../cards/sign-in-link-row";
import { ListGroup } from "../list-group";
import { StateLine } from "../state-line";
import { TextButton } from "../text-button";

type Props = {
  client: ConnectionsClient;
  server: string;
  projects: readonly { id: string; name: string }[];
  failure: string;
  onRetry: () => void;
};

export function ConnectorAccounts({ client, server, projects, failure, onRetry }: Props) {
  const accounts = usePolled((signal) => client.accounts(server, signal), 2500);
  const [isBusy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [pending, setPending] = useState<{ project: string; authorization: ConnectorAuthorization } | null>(null);
  const change = async (account: ConnectorAccount, confirm?: ConnectorOrigins) => {
    const project = account.project_id;
    const needsApproval = !account.signed_in && account.needs_encrypted_store_approval;
    if (needsApproval && !confirm && !window.confirm("Save this connector's sign-in in the encrypted Goblins store inside WSL?")) return;
    setBusy(true);
    setError("");
    setPending(null);
    try {
      if (account.signed_in) {
        await client.signOut(server, project);
      } else {
        setPending({ project, authorization: await client.start(server, project, needsApproval, confirm) });
      }
    } catch (reason) {
      setError(errorMessage(reason));
    } finally {
      if (account.signed_in) accounts.refresh();
      setBusy(false);
    }
  };
  if (failure || accounts.error) {
    const retry = () => {
      onRetry();
      accounts.refresh();
    };
    return <StateLine kind="error" text={failure || accounts.error} onRetry={retry} />;
  }
  if (!accounts.value) return <StateLine kind="loading" />;
  if (!accounts.value.length && !error) return null;
  return (
    <ListGroup label="Project access">
      {accounts.value.map((account) => {
        const project = account.project_id;
        const authorization = !account.signed_in && pending?.project === project ? pending.authorization : null;
        return (
          <Fragment key={project}>
            <AccountLine lead={null} name={projects.find((item) => item.id === project)?.name ?? project} detail={account.signed_in ? "Signed in with OAuth" : "Signed out"}>
              <TextButton disabled={isBusy} onClick={() => void change(account)}>{account.signed_in ? "Sign out" : "Sign in"}</TextButton>
            </AccountLine>
            {authorization && (authorization.link ? (
              <ol><SignInLinkRow number={1} url={authorization.link} onOpen={accounts.refresh} /></ol>
            ) : (
              <div className="grid min-w-0 gap-2 wrap-anywhere">
                <p role="alert">{new URL(authorization.resource_origin).host} will receive access granted at {new URL(authorization.issuer_origin).host}</p>
                <div className="flex flex-wrap gap-2">
                  <TextButton onClick={() => setPending(null)}>Cancel</TextButton>
                  <TextButton onClick={() => void change(account, { resource_origin: authorization.resource_origin, issuer_origin: authorization.issuer_origin })}>Confirm</TextButton>
                </div>
              </div>
            ))}
          </Fragment>
        );
      })}
      {isBusy && <StateLine kind="loading" />}
      {error && <StateLine kind="error" text={error} />}
    </ListGroup>
  );
}
