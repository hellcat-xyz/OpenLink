import { SmartPhone01Icon } from "@hugeicons/core-free-icons";
import { EmptyState } from "../../components/controls";
import { PageHeader } from "../shell/AppShell";

export function DevicesPage() {
  return (
    <>
      <PageHeader title="Devices" />
      <div className="page-body overview-empty">
        <EmptyState
          icon={SmartPhone01Icon}
          title="No paired devices"
          description="Phones you pair with this PC are listed here, with their connection status."
        />
      </div>
    </>
  );
}
