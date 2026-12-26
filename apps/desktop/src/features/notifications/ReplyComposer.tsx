import { useEffect, useRef, useState } from "react";
import { MailReply01Icon, SentIcon } from "@hugeicons/core-free-icons";
import { Button, Kbd } from "../../components/primitives";
import { commands } from "../../lib/bindings";
import { MAX_REPLY_BYTES, replyMessage } from "../../lib/ext";
import type { MirroredNotification } from "../../lib/features";

const encoder = new TextEncoder();

/**
 * Inline reply for one notification. The draft survives new revisions of the notification and
 * recoverable failures; it is cleared only after the phone reports the reply as submitted. The
 * text lives only in this component's state: never stored, never logged.
 */
export function ReplyComposer({ device, n, available }: { device: string; n: MirroredNotification; available: boolean }) {
  const [open, setOpen] = useState(false);
  const [text, setText] = useState("");
  const [sending, setSending] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const area = useRef<HTMLTextAreaElement>(null);
  const state = n.reply_state;
  const pending = sending || state.state === "pending";
  const bytes = encoder.encode(text).length;
  const tooLong = bytes > MAX_REPLY_BYTES;
  const empty = text.trim().length === 0;

  // Clear the draft once the phone confirms submission; keep it for every failure.
  useEffect(() => {
    if (state.state === "done" && state.result === "submitted") {
      setText("");
      setOpen(false);
    }
  }, [state]);

  useEffect(() => {
    if (open) area.current?.focus();
  }, [open]);

  const send = () => {
    if (pending || empty || tooLong || !available || !n.reply) return;
    setSending(true);
    setError(null);
    commands
      .replyNotification(device, n.key, n.reply, text)
      .catch((e: unknown) => setError(String(e)))
      .finally(() => setSending(false));
  };

  const result = state.state === "done" ? state.result : null;
  const status = pending
    ? "Sending…"
    : error
      ? `Not sent. ${error}`
      : result
        ? replyMessage(result)
        : !available && open
          ? "Replying is no longer available for this notification. Your text is kept."
          : null;

  if (!open) {
    return (
      <div className="reply-closed">
        {available ? (
          <Button size="sm" icon={MailReply01Icon} onClick={() => setOpen(true)} aria-keyshortcuts="R">
            Reply
          </Button>
        ) : null}
        {status ? (
          <p className="detail-note" role="status">
            {status}
          </p>
        ) : null}
      </div>
    );
  }

  return (
    <form
      className="reply-composer"
      onSubmit={(event) => {
        event.preventDefault();
        send();
      }}
    >
      <textarea
        ref={area}
        className="text-field reply-text"
        aria-label={`Reply to ${n.app_name}`}
        value={text}
        rows={3}
        disabled={pending}
        aria-invalid={tooLong || undefined}
        onChange={(e) => setText(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter" && e.ctrlKey) {
            e.preventDefault();
            send();
          } else if (e.key === "Escape") {
            e.preventDefault();
            e.stopPropagation();
            setOpen(false);
          }
        }}
      />
      <div className="reply-bar">
        <span className={`reply-count tabular${tooLong ? " over" : ""}`}>
          {bytes}/{MAX_REPLY_BYTES}
        </span>
        <Kbd keys={["Ctrl", "Enter"]} subtle />
        <Button size="sm" variant="ghost" onClick={() => setOpen(false)} disabled={sending}>
          Cancel
        </Button>
        <Button size="sm" variant="primary" icon={SentIcon} type="submit" loading={pending} disabled={empty || tooLong || !available}>
          Send
        </Button>
      </div>
      {status ? (
        <p className="detail-note" role="status">
          {status}
        </p>
      ) : null}
    </form>
  );
}
