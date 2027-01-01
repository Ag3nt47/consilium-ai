import { useEffect, useId, useState, type Ref } from "react";

export default function WorkspaceMermaid({ source, eco, rendered }: { source: string; eco: boolean; rendered?: Ref<HTMLDivElement> }) {
  const reactId = useId();
  const [svg, setSvg] = useState("");
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let live = true;
    const timer = window.setTimeout(async () => {
      try {
        const { default: mermaid } = await import("mermaid");
        mermaid.initialize({
          startOnLoad: false,
          securityLevel: "strict",
          suppressErrorRendering: true,
          htmlLabels: false,
          theme: "dark",
          fontFamily: "ui-monospace, SFMono-Regular, Consolas, monospace",
        });
        const id = `workspace-mermaid-${reactId.replaceAll(":", "")}-${Date.now().toString(36)}`;
        const rendered = await mermaid.render(id, source);
        if (!live) return;
        setSvg(rendered.svg);
        setError(null);
      } catch (reason) {
        if (!live) return;
        setSvg("");
        setError(reason instanceof Error ? reason.message : String(reason));
      }
    }, eco ? 900 : 140);
    return () => {
      live = false;
      window.clearTimeout(timer);
    };
  }, [eco, reactId, source]);

  if (error) {
    return <div className="workspace-renderer-error" role="alert"><b>Mermaid could not render this diagram.</b><span>{error}</span></div>;
  }
  if (!svg) return <div className="project-workspace-state">Rendering Mermaid…</div>;
  return <div ref={rendered} className="workspace-mermaid" aria-label="Mermaid diagram" dangerouslySetInnerHTML={{ __html: svg }} />;
}
