import { ComputerIcon } from "@hugeicons/core-free-icons";
import { Icon } from "../../components/primitives";
import { useApp } from "../../lib/app";

/** This PC's name at the bottom of the sidebar. */
export function SidebarStatus() {
  const info = useApp((state) => state.info);
  return (
    <div className="sidebar-status">
      <Icon icon={ComputerIcon} size={15} />
      <div className="sidebar-status-text">
        <span className="sidebar-status-name">{info?.computer_name ?? "This PC"}</span>
        <span className="sidebar-status-detail">This PC</span>
      </div>
    </div>
  );
}
