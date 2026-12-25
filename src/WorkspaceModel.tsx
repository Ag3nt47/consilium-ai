import { useEffect, useRef, useState } from "react";
import type { ProjectWorkspacePreview } from "./api";
import { createDrawingLoop } from "./drawing-loop.mjs";

export default function WorkspaceModel({ preview, url, eco }: { preview: ProjectWorkspacePreview; url: string; eco: boolean }) {
  const host = useRef<HTMLDivElement>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    const element = host.current;
    const previewUrl = url;
    if (!element || !previewUrl) return;
    let disposed = false;
    let observer: ResizeObserver | null = null;
    const cleanups: Array<() => void> = [];
    const abort = new AbortController();
    const release = () => {
      observer?.disconnect();
      for (const cleanup of cleanups.splice(0).reverse()) cleanup();
      element.replaceChildren();
    };
    setError(null);

    void (async () => {
      try {
        const [THREE, { OrbitControls }, { STLLoader }, { GLTFLoader }] = await Promise.all([
          import("three"),
          import("three/addons/controls/OrbitControls.js"),
          import("three/addons/loaders/STLLoader.js"),
          import("three/addons/loaders/GLTFLoader.js"),
        ]);
        if (disposed) return;
        const renderer = new THREE.WebGLRenderer({ antialias: !eco, alpha: false, powerPreference: eco ? "low-power" : "high-performance" });
        renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, eco ? 1 : 2));
        renderer.setClearColor(0x080d16, 1);
        renderer.outputColorSpace = THREE.SRGBColorSpace;
        element.replaceChildren(renderer.domElement);

        const scene = new THREE.Scene();
        const camera = new THREE.PerspectiveCamera(42, 1, 0.01, 100_000);
        camera.position.set(2.6, 2.1, 3.2);
        scene.add(new THREE.HemisphereLight(0xd9f8ff, 0x18243a, 2.4));
        const key = new THREE.DirectionalLight(0xffffff, 3.2);
        key.position.set(4, 7, 5);
        scene.add(key);
        const controls = new OrbitControls(camera, renderer.domElement);
        controls.enableDamping = true;
        controls.dampingFactor = 0.08;
        controls.screenSpacePanning = true;
        // dispose() frees what was drawn but keeps the context, and a browser allows only a few.
        cleanups.push(() => { renderer.dispose(); renderer.forceContextLoss(); }, () => controls.dispose());

        let object: InstanceType<typeof THREE.Object3D>;
        const extension = preview.path.split(".").pop()?.toLowerCase();
        if (extension === "stl") {
          const response = await fetch(previewUrl, { cache: "no-store", signal: abort.signal });
          if (!response.ok) throw new Error(`Could not read STL (${response.status}).`);
          const geometry = new STLLoader().parse(await response.arrayBuffer());
          geometry.computeVertexNormals();
          const material = new THREE.MeshStandardMaterial({ color: 0x38d7e8, metalness: 0.08, roughness: 0.58 });
          const mesh = new THREE.Mesh(geometry, material);
          object = mesh;
          cleanups.push(() => geometry.dispose(), () => material.dispose());
        } else {
          const sourceUrl = new URL(previewUrl);
          const tokenScope = `/${sourceUrl.pathname.split("/").filter(Boolean)[0]}/`;
          const manager = new THREE.LoadingManager();
          manager.setURLModifier((value) => {
            if (value.startsWith("data:") || value.startsWith("blob:")) return value;
            const resolved = value.startsWith("/") && !value.startsWith("//")
              ? new URL(`${tokenScope}${value.slice(1)}`, previewUrl)
              : new URL(value, previewUrl);
            if (
              resolved.protocol !== sourceUrl.protocol
              || resolved.host !== sourceUrl.host
              || !resolved.pathname.startsWith(tokenScope)
            ) {
              throw new Error("The model references an asset outside this project workspace.");
            }
            return resolved.toString();
          });
          const loaded = await new GLTFLoader(manager).loadAsync(previewUrl);
          object = loaded.scene;
          cleanups.push(() => {
            const geometries = new Set<InstanceType<typeof THREE.BufferGeometry>>();
            const materials = new Set<InstanceType<typeof THREE.Material>>();
            const textures = new Set<InstanceType<typeof THREE.Texture>>();
            loaded.scene.traverse((child) => {
              const mesh = child as InstanceType<typeof THREE.Mesh>;
              if (mesh.geometry) geometries.add(mesh.geometry);
              const childMaterials = Array.isArray(mesh.material) ? mesh.material : mesh.material ? [mesh.material] : [];
              for (const material of childMaterials) materials.add(material);
            });
            for (const material of materials) {
              for (const value of Object.values(material)) if (value instanceof THREE.Texture) textures.add(value);
              material.dispose();
            }
            for (const texture of textures) texture.dispose();
            for (const geometry of geometries) geometry.dispose();
          });
        }
        if (disposed) {
          // Asynchronous loading can finish after a new preview has mounted in this host.
          for (const cleanup of cleanups.splice(0).reverse()) cleanup();
          return;
        }
        scene.add(object);
        const bounds = new THREE.Box3().setFromObject(object);
        if (bounds.isEmpty()) throw new Error("The model contains no visible geometry.");
        const size = bounds.getSize(new THREE.Vector3());
        const center = bounds.getCenter(new THREE.Vector3());
        object.position.sub(center);
        const radius = Math.max(size.x, size.y, size.z, 0.001);
        camera.near = Math.max(radius / 10_000, 0.001);
        camera.far = Math.max(radius * 100, 100);
        camera.position.set(radius * 1.6, radius * 1.25, radius * 2.1);
        camera.updateProjectionMatrix();
        controls.target.set(0, 0, 0);
        controls.update();

        const drawing = createDrawingLoop({
          move: () => controls.update(),
          render: () => renderer.render(scene, camera),
          everyMs: eco ? 180 : 0,
        });
        cleanups.push(() => drawing.stop());
        // The computer's graphics can restart on their own; the picture is then gone.
        renderer.domElement.addEventListener("webglcontextrestored", drawing.redraw);
        const resize = () => {
          const width = element.clientWidth;
          const height = element.clientHeight;
          // A pane that is put away has no size.
          drawing.show(width > 0 && height > 0);
          if (!width || !height) return;
          renderer.setSize(width, height, false);
          camera.aspect = width / height;
          camera.updateProjectionMatrix();
          drawing.redraw();
        };
        observer = new ResizeObserver(resize);
        observer.observe(element);
        resize();
        setError(null);
      } catch (reason) {
        if (!disposed) {
          release();
          setError(reason instanceof Error ? reason.message : String(reason));
        }
      }
    })();

    return () => {
      disposed = true;
      abort.abort();
      release();
    };
  }, [eco, preview.path, preview.revision, url]);

  return (
    <div className="workspace-model">
      <div className="workspace-model-canvas" ref={host} />
      {error && <div className="workspace-renderer-error" role="alert"><b>3D preview unavailable.</b><span>{error}</span></div>}
      {!error && <span className="workspace-model-help">Drag to orbit · wheel to zoom · right-drag to pan</span>}
    </div>
  );
}
