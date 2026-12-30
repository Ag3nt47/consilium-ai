import type * as Three from "three";
import type { OrbitControls as Orbit } from "three/addons/controls/OrbitControls.js";
import type { SpaceGraph } from "./layout.mjs";
import { neighbours } from "./layout.mjs";

export interface Look { colours: Record<string, string>; line: string; text: string; back: string; font: string }
export interface Scene {
  show(graph: SpaceGraph, look: Look): void;
  choose(at: number | null): void;
  /** Turns the whole thing, in parts of a circle. */
  turn(across: number, up: number): void;
  zoom(by: number): void;
  enter(mode: ImmersiveMode, ended: () => void): Promise<void>;
  leave(): void;
  dispose(): void;
}
export type ImmersiveMode = "immersive-vr" | "immersive-ar";
const LABELS = 26;

/**
 * Draws a graph in `host`. It is drawn again only when something changed; in a headset it is
 * drawn for each eye as often as the headset asks. `picked` hears a click, or a trigger pulled.
 */
export async function createScene(host: HTMLElement, picked: (at: number | null) => void): Promise<Scene> {
  const [THREE, { OrbitControls }] = await Promise.all([import("three"), import("three/addons/controls/OrbitControls.js")]);
  const renderer = new THREE.WebGLRenderer({ antialias: true, alpha: true });
  renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 2));
  host.append(renderer.domElement);
  const scene = new THREE.Scene(), camera = new THREE.PerspectiveCamera(48, 1, 0.05, 2000);
  scene.add(new THREE.HemisphereLight(0xffffff, 0x445566, 2.2));
  const sun = new THREE.DirectionalLight(0xffffff, 1.8);
  sun.position.set(3, 6, 5);
  scene.add(sun);
  // What a headset moves and scales. On the screen it stands still and the camera moves.
  const world = new THREE.Group();
  scene.add(world);
  const controls: Orbit = new OrbitControls(camera, renderer.domElement);
  controls.enableDamping = false;

  let graph: SpaceGraph | null = null, look: Look | null = null, chosen: number | null = null, reach = 10, waiting = 0, over = false;
  let balls: Three.InstancedMesh | null = null, lines: Three.LineSegments | null = null;
  const centre = new THREE.Vector3(), labels = new THREE.Group(), held: { dispose(): void }[] = [];
  world.add(labels);

  const draw = () => { if (!waiting && !over && !renderer.xr.isPresenting) waiting = requestAnimationFrame(() => { waiting = 0; if (!over && !renderer.xr.isPresenting) renderer.render(scene, camera); }); };
  controls.addEventListener("change", draw);
  const size = () => {
    const { clientWidth: width, clientHeight: height } = host;
    if (!width || !height || renderer.xr.isPresenting) return;
    renderer.setSize(width, height, false);
    camera.aspect = width / height;
    camera.updateProjectionMatrix();
    draw();
  };
  const watch = new ResizeObserver(size);
  watch.observe(host);

  const wipe = () => {
    for (const thing of held.splice(0)) thing.dispose();
    labels.clear();
    if (balls) { world.remove(balls); balls.dispose(); }
    if (lines) world.remove(lines);
    balls = lines = null;
  };

  function label(text: string, strong: boolean): Three.Sprite {
    const canvas = document.createElement("canvas"), pen = canvas.getContext("2d")!;
    const font = `${strong ? 600 : 400} 44px ${look!.font}`;
    pen.font = font;
    canvas.width = Math.ceil(pen.measureText(text).width) + 32;
    canvas.height = 64;
    pen.font = font;
    pen.globalAlpha = 0.82;
    pen.fillStyle = look!.back;
    pen.fillRect(0, 0, canvas.width, 64);
    pen.globalAlpha = 1;
    pen.fillStyle = look!.text;
    pen.textBaseline = "middle";
    pen.fillText(text, 16, 34);
    const map = new THREE.CanvasTexture(canvas), material = new THREE.SpriteMaterial({ map, depthTest: false });
    map.colorSpace = THREE.SRGBColorSpace;
    const sprite = new THREE.Sprite(material);
    const high = reach * 0.05;
    sprite.scale.set((high * canvas.width) / 64, high, 1);
    sprite.renderOrder = strong ? 3 : 2;
    held.push(map, material);
    return sprite;
  }

  /** Colours and labels for what is chosen: it and what it is joined to stand out. */
  const paint = () => {
    if (!graph || !look || !balls) return;
    for (const thing of held.splice(0)) thing.dispose();
    labels.clear();
    const near = chosen === null ? null : neighbours(graph.edges, chosen);
    const bright = near && new Set([chosen!, ...near.to, ...near.from]);
    const back = new THREE.Color(look.back), colour = new THREE.Color();
    graph.nodes.forEach((node, at) => { colour.set(look!.colours[node.group] ?? look!.line); if (bright && !bright.has(at)) colour.lerp(back, 0.78); balls!.setColorAt(at, colour); });
    balls.instanceColor!.needsUpdate = true;
    if (lines) {
      const colours = lines.geometry.getAttribute("color") as Three.BufferAttribute;
      graph.edges.forEach(([a, b], at) => {
        const on = chosen !== null && (a === chosen || b === chosen);
        colour.set(on ? look!.text : look!.line);
        if (!on) colour.lerp(back, bright ? 0.8 : 0.35);
        colours.setXYZ(at * 2, colour.r, colour.g, colour.b);
        colours.setXYZ(at * 2 + 1, colour.r, colour.g, colour.b);
      });
      colours.needsUpdate = true;
    }
    const named = bright ? [...bright].slice(0, LABELS) : graph.nodes.map((node, at) => ({ at, size: node.size })).sort((a, b) => b.size - a.size).slice(0, LABELS).map(({ at }) => at);
    for (const at of named) {
      const node = graph.nodes[at], sprite = label(node.label, at === chosen);
      sprite.position.set(node.x, node.y + node.size * 0.55 + reach * 0.035, node.z);
      labels.add(sprite);
    }
    draw();
  };

  const ray = new THREE.Raycaster();
  const pick = () => { const hit = balls && ray.intersectObject(balls)[0]; return hit?.instanceId ?? null; };
  let down: [number, number] | null = null;
  const press = (event: PointerEvent) => { down = [event.clientX, event.clientY]; };
  const release = (event: PointerEvent) => {
    // A drag turns the view; only a click that stayed put chooses.
    if (!down || Math.hypot(event.clientX - down[0], event.clientY - down[1]) > 5) return;
    const box = renderer.domElement.getBoundingClientRect();
    ray.setFromCamera(new THREE.Vector2(((event.clientX - box.left) / box.width) * 2 - 1, 1 - ((event.clientY - box.top) / box.height) * 2), camera);
    picked(pick());
  };
  renderer.domElement.addEventListener("pointerdown", press);
  renderer.domElement.addEventListener("pointerup", release);

  // In a headset: point and pull the trigger to choose, squeeze to carry the whole thing, and the
  // stick turns it.
  const hands = [0, 1].map((nth) => {
    const hand = renderer.xr.getController(nth);
    const beam = new THREE.Line(new THREE.BufferGeometry().setFromPoints([new THREE.Vector3(), new THREE.Vector3(0, 0, -4)]), new THREE.LineBasicMaterial({ color: 0xffffff }));
    hand.add(beam);
    let source: XRInputSource | null = null;
    const heard: [string, (event: { data?: XRInputSource }) => void][] = [
      ["connected", (event) => { source = event.data ?? null; }], ["disconnected", () => { source = null; }],
      ["select", () => { hand.updateMatrixWorld(); ray.setFromXRController(hand); picked(pick()); }],
      ["squeezestart", () => hand.attach(world)], ["squeezeend", () => scene.attach(world)],
    ];
    for (const [name, hear] of heard) hand.addEventListener(name as never, hear as never);
    return { hand, beam, stick: () => source?.gamepad?.axes ?? [] };
  });

  let session: XRSession | null = null;
  const home = () => { scene.attach(world); world.position.set(0, 0, 0); world.rotation.set(0, 0, 0); world.scale.setScalar(1); };
  return {
    show(next, nextLook) {
      wipe();
      [graph, look, chosen] = [next, nextLook, null];
      const { nodes, edges } = next;
      // The middle of it, so that a project with one far corner is not pushed to the side.
      const middle = new THREE.Box3().setFromPoints(nodes.map(({ x, y, z }) => new THREE.Vector3(x, y, z))).getCenter(new THREE.Vector3());
      reach = Math.max(4, ...nodes.map(({ x, y, z, size: big }) => middle.distanceTo(new THREE.Vector3(x, y, z)) + big));
      const ball = new THREE.IcosahedronGeometry(0.5, 3), skin = new THREE.MeshStandardMaterial({ roughness: 0.45, metalness: 0.05 });
      balls = new THREE.InstancedMesh(ball, skin, Math.max(1, nodes.length));
      balls.count = nodes.length;
      const put = new THREE.Matrix4();
      nodes.forEach((node, at) => balls!.setMatrixAt(at, put.makeScale(node.size, node.size, node.size).setPosition(node.x, node.y, node.z)));
      balls.computeBoundingSphere();
      balls.addEventListener("dispose", () => { ball.dispose(); skin.dispose(); });
      const points = new Float32Array(edges.flatMap(([a, b]) => [nodes[a].x, nodes[a].y, nodes[a].z, nodes[b].x, nodes[b].y, nodes[b].z]));
      const shape = new THREE.BufferGeometry(), ink = new THREE.LineBasicMaterial({ vertexColors: true, transparent: true, opacity: 0.85 });
      shape.setAttribute("position", new THREE.BufferAttribute(points, 3));
      shape.setAttribute("color", new THREE.BufferAttribute(new Float32Array(points.length), 3));
      lines = new THREE.LineSegments(shape, ink);
      balls.addEventListener("dispose", () => { shape.dispose(); ink.dispose(); });
      world.add(balls, lines);
      const away = (reach / Math.sin((camera.fov * Math.PI) / 360)) * 1.02;
      if (nodes.length) centre.copy(middle);
      camera.position.set(away * 0.45, away * 0.25, away * 0.86).add(centre);
      controls.target.copy(centre);
      controls.maxDistance = away * 3;
      camera.far = away * 8;
      camera.updateProjectionMatrix();
      controls.update();
      paint();
    },
    choose(at) {
      chosen = at;
      const node = at === null ? null : graph?.nodes[at];
      if (node && !renderer.xr.isPresenting) {
        // It is brought to the middle without changing from where one looks.
        const to = new THREE.Vector3(node.x, node.y, node.z), move = to.clone().sub(controls.target);
        controls.target.copy(to);
        camera.position.add(move);
        controls.update();
      }
      paint();
    },
    turn(across, up) {
      const arm = new THREE.Spherical().setFromVector3(camera.position.clone().sub(controls.target));
      arm.theta += across * Math.PI * 2;
      arm.phi = Math.max(0.05, Math.min(Math.PI - 0.05, arm.phi + up * Math.PI * 2));
      camera.position.setFromSpherical(arm).add(controls.target);
      controls.update();
      draw();
    },
    zoom(by) {
      camera.position.sub(controls.target).multiplyScalar(by).add(controls.target);
      controls.update();
      draw();
    },
    async enter(mode, ended) {
      const now = await navigator.xr!.requestSession(mode, { optionalFeatures: ["local-floor", "hand-tracking"] });
      renderer.xr.enabled = true;
      renderer.xr.setReferenceSpaceType("local");
      try { await renderer.xr.setSession(now); } catch (error) { renderer.xr.enabled = false; void now.end().catch(() => {}); throw error; }
      if (over) { void now.end(); return; }
      session = now;
      // About a metre and a half across, in front of the person at the height of the eyes.
      world.scale.setScalar(0.75 / reach);
      world.position.set(0, -0.1, -1.4).addScaledVector(centre, -0.75 / reach);
      hands.forEach(({ hand }) => scene.add(hand));
      now.addEventListener("end", () => {
        session = null;
        renderer.setAnimationLoop(null);
        renderer.xr.enabled = false;
        hands.forEach(({ hand }) => scene.remove(hand));
        home();
        size();
        ended();
      }, { once: true });
      renderer.setAnimationLoop(() => {
        for (const { stick } of hands) { const [, , across = 0] = stick(); if (Math.abs(across) > 0.2) world.rotateY(across * 0.03); }
        renderer.render(scene, camera);
      });
    },
    leave() { void session?.end().catch(() => {}); },
    dispose() {
      over = true;
      void session?.end().catch(() => {});
      cancelAnimationFrame(waiting);
      watch.disconnect();
      controls.dispose();
      wipe();
      hands.forEach(({ beam }) => { beam.geometry.dispose(); (beam.material as Three.Material).dispose(); });
      renderer.dispose();
      // dispose() keeps the context, and a browser allows only a few.
      renderer.forceContextLoss();
      renderer.domElement.remove();
    },
  };
}
