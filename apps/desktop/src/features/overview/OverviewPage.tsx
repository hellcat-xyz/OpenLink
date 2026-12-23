import { SmartPhone01Icon } from "@hugeicons/core-free-icons";
import { EmptyState } from "../../components/controls";
import { PageHeader } from "../shell/AppShell";
import "./overview.css";

export function OverviewPage() {
  return (
    <>
      <PageHeader title="Overview" />
      <div className="page-body overview-empty">
        <EmptyState
          icon={SmartPhone01Icon}
          title="No phone paired yet"
          description="Install OpenLink on your Android phone and pair it with this PC. Its battery and connection status then appear here."
        />
      </div>
    </>
  );
}
