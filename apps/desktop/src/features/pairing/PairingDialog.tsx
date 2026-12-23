import { useEffect, useState, type ReactNode } from "react";
import { Dialog as RadixDialog } from "radix-ui";
import {
  Alert02Icon,
  Cancel01Icon,
  CheckmarkCircle02Icon,
  Clock01Icon,
  Refresh01Icon,
  SecurityCheckIcon,
} from "@hugeicons/core-free-icons";
import { Button, Icon, IconButton } from "../../components/primitives";
import { Notice } from "../../components/controls";
import { useToast } from "../../components/overlays";
import { commands } from "../../lib/bindings";
import { closePairing, engine, openPairing, platformName, useEngine, type PairingView } from "../../lib/engine";
import { QrCode } from "./QrCode";
import "./pairing.css";

/** Current time, ticking once per second while mounted. */
function useNow() {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(timer);
  }, []);
  return now;
}

function remaining(deadline: number, now: number) {
  const seconds = Math.max(0, Math.ceil((deadline - now) / 1000));
  return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;
}

const NOTICES: Record<string, { title: string; body: string }> = {
  invalid_attempt: {
    title: "A device used a wrong or old code",
    body: "It was refused. If that was your phone, scan the code shown here.",
  },
  rejected: { title: "Request rejected", body: "This is a new code; the previous one no longer works." },
  phone_left: { title: "The phone disconnected", body: "Scan the code again to continue." },
  timed_out: { title: "The request timed out", body: "Scan this new code to try again." },
};

function Countdown({ deadline, label }: { deadline: number; label: string }) {
  const now = useNow();
  const urgent = deadline - now < 30_000;
  return (
    <span className={`pairing-countdown${urgent ? " urgent" : ""}`} role="timer" aria-live="off">
      <Icon icon={Clock01Icon} size={13} />
      <span>
        {label} <span className="tabular">{remaining(deadline, now)}</span>
      </span>
    </span>
  );
}

function OpenState({ pairing }: { pairing: Extract<PairingView, { state: "open" }> }) {
  const notice = pairing.notice ? NOTICES[pairing.notice] : undefined;
  return (
    <div className="pairing-open">
      <div className="pairing-qr-plate">
        <QrCode qr={pairing.qr} size={208} />
      </div>
      <div className="pairing-steps">
        <ol>
          <li>Open OpenLink on your Android phone.</li>
          <li>
            Tap <strong>Pair with a PC</strong>.
          </li>
          <li>Point the camera at this code.</li>
        </ol>
        <Countdown deadline={pairing.expires_at_ms} label="Code expires in" />
        {pairing.addresses.length > 0 ? (
          <div className="pairing-address">
            <span className="pairing-address-label">This PC on your network</span>
            <span className="selectable tabular">{pairing.addresses.join(", ")}</span>
          </div>
        ) : (
          <Notice tone="warning" icon={Alert02Icon} title="No local network found">
            Connect this PC to Wi-Fi or Ethernet. The phone needs the same network.
          </Notice>
        )}
        {notice ? (
          <Notice tone="info" icon={Alert02Icon} title={notice.title}>
            {notice.body}
          </Notice>
        ) : null}
      </div>
    </div>
  );
}

function DecisionState({ pairing }: { pairing: Extract<PairingView, { state: "awaiting_decision" }> }) {
  return (
    <div className="pairing-decision">
      <p className="pairing-lead">
        <strong>{pairing.phone_name}</strong> ({platformName(pairing.platform)}) wants to pair with this PC.
      </p>
      <div className="pairing-sas" aria-label={`Verification code ${pairing.sas.split("").join(" ")}`}>
        {pairing.sas}
      </div>
      <p className="pairing-hint">
        Check that your phone shows the same code. Accept only if both codes match.
      </p>
      <Countdown deadline={pairing.deadline_ms} label="Waiting for your decision" />
    </div>
  );
}

function ResultState({ icon, tone, title, children }: { icon: typeof CheckmarkCircle02Icon; tone: "success" | "warning" | "danger"; title: string; children: ReactNode }) {
  return (
    <div className="pairing-result">
      <span className={`pairing-result-icon tone-${tone}`}>
        <Icon icon={icon} size={22} />
      </span>
      <h3>{title}</h3>
      <p>{children}</p>
    </div>
  );
}

export function PairingDialog() {
  const open = useEngine((s) => s.pairingOpen);
  const pairing = useEngine((s) => s.view?.pairing);
  const status = useEngine((s) => s.view?.status);
  const toast = useToast();
  const [busy, setBusy] = useState(false);

  const fail = (error: unknown) => toast({ title: "Pairing", description: String(error), tone: "danger" });
  const decide = (requestId: number, accept: boolean) => {
    setBusy(true);
    commands
      .decidePairing(requestId, accept)
      .catch(fail)
      .finally(() => setBusy(false));
  };

  let title = "Pair a device";
  let body: ReactNode = null;
  let footer: ReactNode = null;

  if (status && status.state === "failed") {
    body = (
      <ResultState icon={Alert02Icon} tone="danger" title={status.title}>
        {status.detail}
      </ResultState>
    );
    footer = <Button onClick={() => void closePairing()}>Close</Button>;
  } else if (!pairing || pairing.state === "closed") {
    body = <div className="pairing-loading" aria-busy="true" />;
  } else if (pairing.state === "open") {
    body = <OpenState pairing={pairing} />;
    footer = (
      <>
        <Button variant="ghost" icon={Refresh01Icon} onClick={() => void openPairing().catch(fail)}>
          New code
        </Button>
        <span className="dialog-footer-spacer" />
        <Button onClick={() => void closePairing()}>Cancel</Button>
      </>
    );
  } else if (pairing.state === "awaiting_decision") {
    title = "Confirm the code";
    body = <DecisionState pairing={pairing} />;
    footer = (
      <>
        <Button variant="danger" disabled={busy} onClick={() => decide(pairing.request_id, false)}>
          Reject
        </Button>
        <span className="dialog-footer-spacer" />
        <Button variant="primary" icon={SecurityCheckIcon} loading={busy} onClick={() => decide(pairing.request_id, true)} autoFocus>
          Codes match, pair
        </Button>
      </>
    );
  } else if (pairing.state === "succeeded") {
    title = "Paired";
    body = (
      <ResultState icon={CheckmarkCircle02Icon} tone="success" title={`${pairing.name} is paired`}>
        It connects automatically whenever this PC and the phone are on the same network.
      </ResultState>
    );
    footer = (
      <Button variant="primary" onClick={() => void closePairing()} autoFocus>
        Done
      </Button>
    );
  } else if (pairing.state === "expired") {
    body = (
      <ResultState icon={Clock01Icon} tone="warning" title="The code expired">
        Codes are valid for five minutes. Show a new code to continue.
      </ResultState>
    );
    footer = (
      <>
        <Button onClick={() => void closePairing()}>Close</Button>
        <Button variant="primary" icon={Refresh01Icon} onClick={() => void openPairing().catch(fail)} autoFocus>
          New code
        </Button>
      </>
    );
  } else {
    body = (
      <ResultState icon={Alert02Icon} tone="danger" title="The phone could not be saved">
        OpenLink could not write its list of paired devices, so nothing was paired. Check that the
        disk is not full, then try again.
      </ResultState>
    );
    footer = (
      <>
        <Button onClick={() => void closePairing()}>Close</Button>
        <Button variant="primary" onClick={() => void openPairing().catch(fail)}>
          Try again
        </Button>
      </>
    );
  }

  return (
    <RadixDialog.Root
      open={open}
      onOpenChange={(next) => {
        if (!next) void closePairing();
        else engine.set({ pairingOpen: true });
      }}
    >
      <RadixDialog.Portal>
        <RadixDialog.Overlay className="dialog-overlay" />
        <RadixDialog.Content
          className="dialog pairing-dialog"
          aria-describedby={undefined}
          // Focus the dialog itself, not the close button, so its tooltip does not cover the steps.
          onOpenAutoFocus={(event) => {
            event.preventDefault();
            (event.currentTarget as HTMLElement | null)?.focus();
          }}
          tabIndex={-1}
        >
          <header className="dialog-header">
            <RadixDialog.Title className="dialog-title">{title}</RadixDialog.Title>
            <RadixDialog.Close asChild>
              <IconButton icon={Cancel01Icon} label="Close" shortcut={["Esc"]} size="sm" />
            </RadixDialog.Close>
          </header>
          <div className="dialog-body pairing-body">{body}</div>
          {footer ? <footer className="dialog-footer">{footer}</footer> : null}
        </RadixDialog.Content>
      </RadixDialog.Portal>
    </RadixDialog.Root>
  );
}
