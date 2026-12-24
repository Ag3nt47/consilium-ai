import { useEffect, useRef, useState, type MutableRefObject } from "react";
import type { ModelData } from "./genui.mjs";

/** The model as a file's text, made when asked for. */
export interface ModelExports { stl(): Promise<string>; obj(): Promise<string> }

const FALLBACK_COLORS = [0x38d7e8, 0x7ee081, 0xf2b84b, 0xb69cff, 0xf27ea9, 0x5fb0ff, 0xc9d36b, 0xf28b6b];

/**
 * A 3D object drawn from a model widget's parts: drag to turn it, scroll to zoom. The parts are
 * checked numbers (genui.mjs); this file turns each one into a solid. Nothing is loaded from the
 * network or from a file. The scene exists only while the card is on screen, so a long chat with
 * many models never holds more than a few graphics contexts.
 */
export default function WidgetModel({ data, exports }: { data: ModelData; exports: MutableRefObject<ModelExports | null> }) {
  const host = useRef<HTMLDivElement>(null);
  const [visible, setVisible] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    const element = host.current;
    if (!element) return;
    const observer = new IntersectionObserver(([entry]) => setVisible(entry.isIntersecting), { rootMargin: "200px" });
    observer.observe(element);
    return () => observer.disconnect();
  }, []);

  useEffect(() => {
    const element = host.current;
    if (!element || !visible) return;
    let disposed = false;
    const cleanups: Array<() => void> = [];
    setError(null);
    void (async () => {
      try {
        const [THREE, { OrbitControls }] = await Promise.all([import("three"), import("three/addons/controls/OrbitControls.js")]);
        if (disposed) return;
        const renderer = new THREE.WebGLRenderer({ antialias: true, alpha: true });
        renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 2));
        renderer.outputColorSpace = THREE.SRGBColorSpace;
        element.replaceChildren(renderer.domElement);
        const scene = new THREE.Scene();
        const camera = new THREE.PerspectiveCamera(42, 1, 0.01, 100_000);
        scene.add(new THREE.HemisphereLight(0xffffff, 0x334455, 2.2));
        const key = new THREE.DirectionalLight(0xffffff, 2.8);
        key.position.set(4, 7, 5);
        scene.add(key);
        const controls = new OrbitControls(camera, renderer.domElement);
        cleanups.push(() => controls.dispose(), () => renderer.dispose(), () => element.replaceChildren());

        const group = new THREE.Group();
        data.parts.forEach((part, index) => {
          let geometry: ConstructorParameters<typeof THREE.Mesh>[0] & { dispose(): void };
          if (part.shape === "box") geometry = new THREE.BoxGeometry(...part.size);
          else if (part.shape === "sphere") geometry = new THREE.SphereGeometry(part.radius, 32, 20);
          else if (part.shape === "cylinder") geometry = new THREE.CylinderGeometry(part.radiusTop, part.radius, part.height, 40);
          else if (part.shape === "cone") geometry = new THREE.ConeGeometry(part.radius, part.height, 40);
          else if (part.shape === "capsule") geometry = new THREE.CapsuleGeometry(part.radius, part.height, 8, 24);
          else if (part.shape === "torus") geometry = new THREE.TorusGeometry(part.radius, part.tube, 20, 64);
          else if (part.shape === "lathe") geometry = new THREE.LatheGeometry(part.profile.map(([radius, y]) => new THREE.Vector2(radius, y)), 48);
          else {
            const outline = new THREE.Shape(part.outline.map(([x, y]) => new THREE.Vector2(x, y)));
            geometry = new THREE.ExtrudeGeometry(outline, { depth: part.depth, bevelEnabled: false });
          }
          const material = new THREE.MeshStandardMaterial({
            color: part.color || FALLBACK_COLORS[index % FALLBACK_COLORS.length], metalness: 0.08, roughness: 0.6, side: THREE.DoubleSide,
          });
          const mesh = new THREE.Mesh(geometry, material);
          mesh.name = part.name;
          mesh.position.set(...part.position);
          mesh.rotation.set(...(part.rotation.map((degrees) => (degrees * Math.PI) / 180) as [number, number, number]));
          group.add(mesh);
          cleanups.push(() => geometry.dispose(), () => material.dispose());
        });
        scene.add(group);

        const bounds = new THREE.Box3().setFromObject(group);
        const extent = bounds.getSize(new THREE.Vector3());
        const centre = bounds.getCenter(new THREE.Vector3());
        const radius = Math.max(extent.x, extent.y, extent.z, 0.001);
        camera.near = radius / 1000;
        camera.far = radius * 100;
        camera.position.set(centre.x + radius * 1.5, centre.y + radius * 1.1, centre.z + radius * 1.9);
        controls.target.copy(centre);
        controls.update();

        // Drawn only when something changed: a still model costs nothing.
        const draw = () => renderer.render(scene, camera);
        const resize = () => {
          const width = Math.max(1, element.clientWidth);
          const height = Math.max(1, element.clientHeight);
          renderer.setSize(width, height, false);
          camera.aspect = width / height;
          camera.updateProjectionMatrix();
          draw();
        };
        controls.addEventListener("change", draw);
        const sized = new ResizeObserver(resize);
        sized.observe(element);
        cleanups.push(() => sized.disconnect());
        resize();

        exports.current = {
          stl: async () => new (await import("three/addons/exporters/STLExporter.js")).STLExporter().parse(group),
          obj: async () => new (await import("three/addons/exporters/OBJExporter.js")).OBJExporter().parse(group),
        };
        cleanups.push(() => { exports.current = null; });
        if (disposed) for (const cleanup of cleanups.splice(0).reverse()) cleanup();
      } catch (reason) {
        if (!disposed) setError(reason instanceof Error ? reason.message : "This model could not be drawn.");
      }
    })();
    return () => {
      disposed = true;
      for (const cleanup of cleanups.splice(0).reverse()) cleanup();
    };
  }, [data, exports, visible]);

  return (
    <div className="genui-model">
      <div ref={host} className="genui-model-view" role="img" aria-label={`3D model with ${data.parts.length} parts. Drag to turn it, scroll to zoom.`} />
      {error && <div className="genui-error" role="alert">{error}</div>}
      {data.note && <small>{data.note}</small>}
    </div>
  );
}
