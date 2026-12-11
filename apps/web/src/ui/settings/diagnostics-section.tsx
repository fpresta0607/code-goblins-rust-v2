import type { DoctorReport, ProjectRef } from "../../settings-api";
import { AccountLine } from "../cards/account-line";
import { CHECK_BLOCK_CLASSES, RESULT_WORDS } from "../check-result";
import { diagnosticChecks } from "../diagnostics-rules";
import { joinClasses } from "../join-classes";
import type { Loadable } from "../loadable";
import { Loaded } from "../loaded";
import { TextButton } from "../text-button";

type DiagnosticsSectionProps = {
  diagnostics: Loadable<DoctorReport>;
  projects: Loadable<readonly ProjectRef[]>;
  onRecheck: () => void;
};

export function DiagnosticsSection({ diagnostics, projects, onRecheck }: DiagnosticsSectionProps) {
  const named = projects.status === "ready" ? projects.data : [];
  return (
    <Loaded state={diagnostics} unavailable="Diagnostics are not reported yet" onRetry={onRecheck}>
      {(report) => (
        <>
          <ul aria-label="Checks" className="grid gap-1">
            {diagnosticChecks(report, named).map((check) => (
              <li key={check.id} data-setting={`check:${check.id}`}>
                <AccountLine
                  lead={
                    <span role="img" aria-label={RESULT_WORDS[check.result]} className="mx-1 grid size-icon-lg flex-none place-items-center">
                      <i className={joinClasses("size-2", CHECK_BLOCK_CLASSES[check.result])} />
                    </span>
                  }
                  name={check.name}
                  detail={check.detail}
                />
              </li>
            ))}
          </ul>
          <div>
            <TextButton onClick={onRecheck}>Check again</TextButton>
          </div>
        </>
      )}
    </Loaded>
  );
}
