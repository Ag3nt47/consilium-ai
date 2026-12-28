/** Keep the Council row recognizable when the list is condensed. */
export function HarnessIcon({ id }: { id: string }) {
  return <svg aria-hidden="true" viewBox="0 0 24 24" width="24" height="24" fill="none"
    stroke="currentColor" strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round">
    {id === "super" ? <>
      <rect x="5" y="5" width="14" height="14" rx="3" />
      <path d="M9 2v3m6-3v3M9 19v3m6-3v3M2 9h3m-3 6h3M19 9h3m-3 6h3M13 8l-4 5h4l-1 3 4-5h-4z" />
    </> : id === "game" ? <>
      <path d="M8 6h8c3 0 4 2 5 7l1 4c.5 3-2 4-4 2l-3-3H9l-3 3c-2 2-4.5 1-4-2l1-4c1-5 2-7 5-7Z" />
      <path d="M6 11h4m-2-2v4m7-1h.2m2-2h.2" />
    </> : id === "code" ? <path d="m7 6-5 6 5 6m10-12 5 6-5 6M14 4l-4 16" />
      : id.startsWith("app:") ? <><rect x="3" y="4" width="18" height="16" rx="2" /><path d="M3 9h18m-14-2.5h.1" /></>
      : <path d="M4 6h6m5 0h5M4 12h11m4 0h1M4 18h2m5 0h9M10 4v4h5V4Zm5 6v4h4v-4Zm-9 6v4h5v-4Z" />}
  </svg>;
}
