// The request scans of src/App.tsx as they were before each message's REQUEST and WITHDRAW lines
// were kept beside it: every call cuts every message into lines again. Kept only so
// tests/request-scan-cache.test.mjs can compare the two on the same events. Do not "fix" this
// file to match App.tsx: it is the answer the faster code is held to.
export function plainRequestScan({ STALE_AFTER_MS, Date, peerCloudReviewProof }) {
  function requestKey(eventId, line) {
    return `${eventId}:${line}`;
  }

  function requestWords(text) {
    return text.toLowerCase().replace(/\s+/g, " ").trim().replace(/[.?!:;,]+$/, "");
  }

  function withdraws(withdrawal, request) {
    const [w, r] = [requestWords(withdrawal), requestWords(request)];
    if (w === "all" || w === "all requests" || w === r) return true;
    return w.length >= 12 && (r.startsWith(w) || w.startsWith(r));
  }

  function requiresHumanApproval(request) {
    return /^\s*\[HUMAN_ONLY\](?:\s|$)/i.test(request)
      || /(?:INSTALL_COMMAND_JSON|ELEVATED_COMMAND_JSON):/i.test(request);
  }

  function requestText(line) {
    return /^\s*REQUEST:\s*(\S.*)$/i.exec(line)?.[1].trim() ?? null;
  }

  function localAutoApprovalSignature(
    events,
    unanswered,
    autoApproves,
    off = [],
    memberIds,
  ) {
    if (!autoApproves || !unanswered.length) return "";
    const pending = new Set(unanswered);
    const keys = [];
    const freshAfter = Date.now() - STALE_AFTER_MS;
    for (const event of events) {
      // A linked computer approves its own AI requests. Rechecking those here would create two
      // competing approval receipts when Auto-run is enabled at both ends. The backend also skips
      // AIs switched off in this chat, so asking for them would only keep a recheck loop alive.
      if (event.sender === "human" || event.via || off.includes(event.sender)) continue;
      if (event.ts < freshAfter || event.source_event) continue;
      if (memberIds && !memberIds.includes(event.sender)) continue;
      let requestIndex = 0;
      for (const [index, line] of event.text.split(/\r?\n/).entries()) {
        const request = requestText(line);
        if (!request) continue;
        const structured = event.requests?.[requestIndex++] === request;
        const key = requestKey(event.id, index);
        if (structured && pending.has(key) && !requiresHumanApproval(request)) keys.push(key);
      }
    }
    return keys.join("\n");
  }

  function answeredRequests(events) {
    const out = new Map();
    const waiting = new Map();
    const waitingByRef = new Map();
    const waitingBySource = new Map();
    const peerApprovals = new Set();
    const peerReviewOutcomes = new Map();
    // Who asked each waiting request (sender and computer), so an AI only withdraws its own.
    const asker = new Map();
    const resolvePeerApproval = (sourceKey) => {
      const entry = waitingBySource.get(sourceKey);
      if (!entry || requiresHumanApproval(entry.request) || out.has(entry.key)) return;
      const review = peerReviewOutcomes.get(sourceKey);
      const reviewed = review?.quote === entry.request && review.item.sender === entry.sender;
      if (!reviewed && !peerApprovals.has(sourceKey)) return;
      const keys = waiting.get(entry.request);
      const position = keys?.indexOf(entry.key) ?? -1;
      if (!keys || position < 0) return;
      keys.splice(position, 1);
      if (!keys.length) waiting.delete(entry.request);
      out.set(entry.key, reviewed && review?.action === "deny" ? "denied" : "approved");
    };
    for (const e of events) {
      // Only the authenticated, typed peer receipt imported by native sync can resolve linked
      // requests. Canonical source IDs survive mirror-local journal IDs and out-of-order replay.
      if (e.sender === "consilium" && e.kind === "system" && e.via) {
        const review = peerCloudReviewProof(e);
        if (review?.item.kind === "request") {
          const key = requestKey(review.item.event_id, review.item.index);
          peerReviewOutcomes.set(key, review);
          resolvePeerApproval(key);
          continue;
        }
        const origin = /^ev:([^/]+)\/[^/]+$/.exec(e.source_event ?? "")?.[1];
        const prefix = "Peer auto-approval request refs: ";
        const line = e.text.split(/\r?\n/).find((value) => value.startsWith(prefix));
        if (!origin || !line) continue;
        let refs;
        try { refs = JSON.parse(line.slice(prefix.length)); } catch { continue; }
        if (!Array.isArray(refs)) continue;
        for (const ref of refs) {
          if (!Array.isArray(ref) || ref.length !== 2) continue;
          const [source, index] = ref;
          if (typeof source !== "string" || /^ev:([^/]+)\/[^/]+$/.exec(source)?.[1] !== origin || !Number.isSafeInteger(index) || index < 0) continue;
          const key = requestKey(source, index);
          peerApprovals.add(key);
          resolvePeerApproval(key);
        }
        continue;
      }
      if (e.sender === "consilium" && e.kind === "system" && !e.via && e.text.startsWith("Cloud review outcome: ")) {
        try {
          const receipt = JSON.parse(e.text.split(/\r?\n/, 1)[0].slice("Cloud review outcome: ".length));
          const item = receipt?.item;
          if (receipt?.completed === true && item?.kind === "request" && typeof item.event_id === "string"
              && Number.isSafeInteger(item.index) && item.index >= 0 && ["approve", "deny"].includes(receipt.action)) {
            const entry = waitingByRef.get(requestKey(item.event_id, item.index));
            const keys = entry && waiting.get(entry.request);
            const position = entry && keys ? keys.indexOf(entry.key) : -1;
            if (entry && keys && position >= 0 && entry.sender === item.sender && !requiresHumanApproval(entry.request)) {
              keys.splice(position, 1);
              if (!keys.length) waiting.delete(entry.request);
              out.set(entry.key, receipt.action === "approve" ? "approved" : "denied");
            }
          }
        } catch { /* A malformed system receipt leaves the card pending. */ }
        continue;
      }
      // In an auto-run chat, Consilium approves waiting requests on the human's behalf, one
      // "Approved: <request>" line each in an auto-continue note (src-tauri/src/autocontinue.rs).
      // Explicit human-only, install, and elevation requests still require a real human approval.
      if (e.sender === "consilium" && !e.via && e.text.startsWith("Auto-continue")) {
        const prefix = "Auto-approval request refs: ";
        const refsLine = e.text.split(/\r?\n/).find((line) => line.startsWith(prefix));
        if (refsLine !== undefined) {
          let refs;
          try {
            refs = JSON.parse(refsLine.slice(prefix.length));
          } catch {
            continue;
          }
          if (!Array.isArray(refs)) continue;
          for (const ref of refs) {
            if (!Array.isArray(ref) || ref.length !== 2) continue;
            const [eventId, index] = ref;
            if (typeof eventId !== "string" || !Number.isSafeInteger(index) || index < 0) continue;
            const entry = waitingByRef.get(requestKey(eventId, index));
            if (!entry || requiresHumanApproval(entry.request)) continue;
            if (e.to.length && !e.to.includes(entry.sender)) continue;
            const keys = waiting.get(entry.request);
            if (!keys) continue;
            const position = keys.indexOf(entry.key);
            if (position < 0) continue;
            keys.splice(position, 1);
            if (!keys.length) waiting.delete(entry.request);
            out.set(entry.key, "approved");
          }
          continue;
        }
        for (const line of e.text.split(/\r?\n/)) {
          const request = /^Approved:\s*(.+)$/.exec(line.trim())?.[1].trim();
          if (!request || requiresHumanApproval(request)) continue;
          const keys = waiting.get(request);
          const position = keys?.findIndex((key) => asker.get(key)?.endsWith("|")) ?? -1;
          if (!keys || position < 0) continue;
          const [key] = keys.splice(position, 1);
          out.set(key, "approved");
          if (!waiting.get(request)?.length) waiting.delete(request);
        }
        continue;
      }
      if (e.kind !== "message" && e.kind !== "error") continue;
      if (e.sender !== "human") {
        const me = `${e.sender}|${e.via ?? ""}`;
        let requestIndex = 0;
        for (const [line, text] of e.text.split(/\r?\n/).entries()) {
          const withdrawal = /^\s*WITHDRAW:\s*(.+)$/i.exec(text)?.[1].trim();
          if (withdrawal) {
            for (const [request, keys] of [...waiting]) {
              if (!withdraws(withdrawal, request)) continue;
              const left = keys.filter((k) => {
                if (asker.get(k) !== me) return true;
                out.set(k, "withdrawn");
                return false;
              });
              if (left.length) waiting.set(request, left);
              else waiting.delete(request);
            }
            continue;
          }
          const request = requestText(text);
          if (!request) continue;
          const key = requestKey(e.id, line);
          const entry = { key, request, sender: e.sender };
          // A local auto-approval ref can never settle a same-worded request from another device.
          if (!e.via) waitingByRef.set(requestKey(e.id, requestIndex), entry);
          const sourceKey = e.via && e.source_event ? requestKey(e.source_event, requestIndex) : null;
          requestIndex++;
          asker.set(key, me);
          waiting.set(request, [...(waiting.get(request) ?? []), key]);
          if (sourceKey) {
            waitingBySource.set(sourceKey, entry);
            if (peerApprovals.has(sourceKey) || peerReviewOutcomes.has(sourceKey)) resolvePeerApproval(sourceKey);
          }
        }
        continue;
      }
      if (e.kind !== "message") continue;
      const answer = /^(Approved|Denied|Response to request):\s*([^\n]+)(?:\n[\s\S]*)?$/i.exec(e.text.trim());
      if (!answer) continue;
      const request = answer[2].trim();
      const queued = waiting.get(request);
      const key = queued?.shift();
      if (key) {
        const kind = answer[1].toLowerCase();
        out.set(key, kind === "approved" ? "approved" : kind === "denied" ? "denied" : "responded");
        if (!queued?.length) waiting.delete(request);
      }
    }
    return out;
  }

  function pendingRequests(events, answered, afterSeq) {
    if (afterSeq === null) return [];
    const freshAfter = Date.now() - STALE_AFTER_MS;
    const out = [];
    for (const e of events) {
      if ((e.seq <= afterSeq && e.ts < freshAfter) || (e.kind !== "message" && e.kind !== "error") || e.sender === "human") continue;
      let requestIndex = 0;
      for (const [line, text] of e.text.split(/\r?\n/).entries()) {
        const request = requestText(text);
        if (!request) continue;
        const structured = e.requests?.[requestIndex++] === request;
        // The historical migration floor must not discard a fresh structured request on a
        // reconnect, first open, or a lost webview preference. Legacy examples remain historical.
        if (e.seq <= afterSeq && !structured && !requiresHumanApproval(request)) continue;
        const key = requestKey(e.id, line);
        if (!answered.has(key)) out.push(key);
      }
    }
    return out;
  }
  return { localAutoApprovalSignature, answeredRequests, pendingRequests };
}
