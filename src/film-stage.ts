// Draws a film: the sets and characters of its cast, built once from their model cards, posed,
// lit and filmed for any moment asked for, with the words, weather and drawn effects laid over.
// The film card plays it, makes its storyboard and saves it as a video with the same `draw`.
import type * as Three from "three";
import { blinkAt, actingAt, mouthAt, shotAt, TWOS, valueAt } from "./film-plan.mjs";
import type { FilmData, FilmShot, ModelData, Surroundings } from "./genui.mjs";
import { buildModel, clipOf, degrees, drawnLight, makeInk, skyDome, starField, type BuiltModel, type ThreeModule } from "./model-build";
import type { Surfaces } from "./model-surfaces";
import { layEffects, layWords, paper } from "./film-overlay";

export interface FilmLook { sketch: boolean; words: boolean }
export interface FilmStage {
  /** The finished picture: what the card shows and what a video is made of. */
  canvas: HTMLCanvasElement;
  size(width: number, height: number): void;
  /** Draws one moment, in seconds from the film's start. */
  draw(time: number, look: FilmLook): void;
  triangles: number;
  dispose(): void;
}

const PLAIN: Surroundings = { sky: null, sun: null, shadows: true, water: null, haze: 0, light: 1, sunColor: "", shade: "", stars: 0, disc: true };
const FAR = 900;

interface Player { built: BuiltModel; data: ModelData; mixer: Three.AnimationMixer; actions: Map<string, Three.AnimationAction>; seed: number }

export function createFilmStage(THREE: ThreeModule, film: FilmData, cast: Map<string, ModelData>, surfaces: Surfaces): FilmStage {
  const cleanups: (() => void)[] = [];
  const renderer = new THREE.WebGLRenderer({ antialias: true, alpha: false, preserveDrawingBuffer: true });
  renderer.setPixelRatio(1);
  renderer.outputColorSpace = THREE.SRGBColorSpace;
  renderer.shadowMap.enabled = true;
  renderer.shadowMap.type = THREE.PCFShadowMap;
  cleanups.push(() => { renderer.forceContextLoss(); renderer.dispose(); });
  const scene = new THREE.Scene();
  const camera = new THREE.PerspectiveCamera(35, 16 / 9, 0.05, FAR * 2.2);
  const fill = new THREE.HemisphereLight(0xffffff, 0xffffff, Math.PI);
  const key = new THREE.DirectionalLight(0xffffff, Math.PI);
  key.castShadow = true;
  key.shadow.mapSize.set(2048, 2048);
  key.shadow.bias = -0.0006;
  scene.add(fill, key, key.target);
  cleanups.push(() => key.shadow.map?.dispose());
  const fog = new THREE.Fog(0xffffff, 1, FAR * 2);
  scene.fog = fog;
  const ink = makeInk(THREE);
  const drawn = film.style === "realistic" ? "cartoon" : film.style;

  const players = new Map<string, Player>();
  let triangles = 0;
  for (const [index, member] of film.cast.entries()) {
    const data = cast.get(member.id);
    if (!data) continue;
    const built = buildModel(THREE, data, cleanups, drawn, surfaces, ink);
    built.draw(film.style !== "realistic");
    built.line(0.01);
    built.group.visible = false;
    scene.add(built.group);
    const mixer = new THREE.AnimationMixer(built.group);
    const actions = new Map<string, Three.AnimationAction>();
    for (const clip of data.animations) {
      const action = mixer.clipAction(clipOf(THREE, clip, built.joints));
      action.setLoop(clip.loop ? THREE.LoopRepeat : THREE.LoopOnce, Infinity);
      action.clampWhenFinished = true;
      actions.set(clip.id, action);
    }
    cleanups.push(() => mixer.stopAllAction());
    players.set(member.id, { built, data, mixer, actions, seed: index + 1 });
    triangles += built.triangles;
  }

  // What is behind everything: a sky, its stars, its sun. Each is made the first time a shot has it.
  const backs = new Map<string, Three.Object3D>();
  const back = (name: string, make: () => Three.Mesh) => {
    let known = backs.get(name);
    if (!known) {
      const mesh = make();
      known = mesh;
      backs.set(name, mesh);
      scene.add(mesh);
      cleanups.push(() => mesh.geometry.dispose(), () => (mesh.material as Three.Material).dispose());
    }
    known.visible = true;
    return known;
  };
  const flat = (options: Three.MeshBasicMaterialParameters) => new THREE.MeshBasicMaterial({ fog: false, toneMapped: false, ...options });
  const ripples = new THREE.CanvasTexture(waveMarks());
  ripples.wrapS = ripples.wrapT = THREE.RepeatWrapping;
  ripples.anisotropy = 8;
  cleanups.push(() => ripples.dispose());
  let sketching = false;

  const base = document.createElement("canvas");
  const canvas = document.createElement("canvas");
  const small = document.createElement("canvas");
  const held = document.createElement("canvas");
  let width = 0, height = 0, shown = "", heldFor = -1;
  const pen = canvas.getContext("2d")!;

  const surroundingsOf = (shot: FilmShot): Surroundings => ({ ...PLAIN, ...(shot.set ? players.get(shot.set)?.data.scene ?? {} : {}), ...shot.scene });

  /** Stands everyone where they are at one moment of a shot. */
  const pose = (shot: FilmShot, at: number) => {
    for (const player of players.values()) player.built.group.visible = false;
    const stand = (who: string) => shot.actors.find((actor) => actor.who === who);
    const ids = new Set([...(shot.set ? [shot.set] : []), ...shot.actors.map((actor) => actor.who)]);
    for (const id of ids) {
      const player = players.get(id);
      if (!player) continue;
      const actor = stand(id);
      const { group } = player.built;
      group.visible = true;
      if (group.parent !== scene) scene.add(group);
      const place = actor ? valueAt(actor.at, at) : [0, 0, 0];
      group.position.set(place[0], place[1], place[2]);
      const tilt = actor?.tilt ?? [0, 0, 0];
      group.rotation.set(degrees(tilt[0]), degrees((actor ? valueAt(actor.turn, at)[0] : 0) + tilt[1]), degrees(tilt[2]));
      group.scale.setScalar(actor ? valueAt(actor.size, at)[0] : 1);
      player.built.shine(actor ? valueAt(actor.glow, at)[0] : 1);
      const acting = actingAt(actor ?? { acts: [] }, at);
      player.mixer.stopAllAction();
      for (const clip of acting.clips) {
        const action = player.actions.get(clip.play);
        if (!action) continue;
        const length = action.getClip().duration;
        action.reset();
        action.enabled = true;
        action.setEffectiveWeight(clip.weight);
        action.setEffectiveTimeScale(1);
        action.time = action.loop === THREE.LoopOnce ? Math.min(clip.time, length - 1e-4) : clip.time % length;
        action.play();
      }
      player.mixer.update(0);
      if (player.built.hasFace) {
        const blink = acting.shut ? 1 : ["surprised", "afraid", "awe", "determined"].includes(acting.mood) ? 0 : blinkAt(player.seed + shot.seconds, at);
        player.built.face({ mood: acting.mood, was: acting.was, mix: acting.mix, blink, mouth: mouthAt(shot, id, at), look: acting.look });
      }
    }
    // Then what is held goes into the hand that holds it.
    for (const actor of shot.actors) {
      if (!actor.on) continue;
      const player = players.get(actor.who), holder = players.get(actor.on.who);
      const joint = holder && (holder.built.joints.get(actor.on.part) ?? holder.built.group);
      if (player && joint) joint.add(player.built.group);
    }
  };

  const light = (shot: FilmShot, at: number, sketch: boolean) => {
    const world = surroundingsOf(shot);
    for (const object of backs.values()) object.visible = false;
    if (sketching !== sketch) { sketching = sketch; for (const player of players.values()) player.built.outlineScenery(sketch); }
    ink.sketch.value = sketch ? 1 : 0;
    const lit = sketch ? "#ffffff" : world.sunColor || "#fff6e6", shade = sketch ? "#d9d6d2" : world.shade || "#a99bc6";
    drawnLight(THREE, key, fill, lit, shade, sketch ? 1 : world.light * valueAt(shot.light, at)[0], ink);
    if (sketch) { ink.tint.value.set(0xffffff); ink.rim.value.set(0); }
    // The light falls on the middle of what the shot looks at, however the camera moves in it.
    const middle = new THREE.Vector3(), one = new THREE.Vector3();
    for (const place of shot.camera.to) middle.add(one.fromArray(place, 1));
    middle.divideScalar(shot.camera.to.length);
    let reach = 1.5;
    for (const place of shot.camera.from) reach = Math.max(reach, Math.min(70, middle.distanceTo(one.fromArray(place, 1)) * 0.9));
    const sun = new THREE.Vector3(...(world.sun ?? [4, 7, 5])).normalize();
    key.target.position.copy(middle);
    key.position.copy(middle).addScaledVector(sun, reach * 4);
    key.castShadow = world.shadows;
    Object.assign(key.shadow.camera, { left: -reach, right: reach, top: reach, bottom: -reach, near: reach * 0.1, far: reach * 9 });
    key.shadow.camera.updateProjectionMatrix();
    key.shadow.normalBias = reach * 0.006;
    const sky = sketch ? null : world.sky;
    scene.background = new THREE.Color(sketch ? paper : sky ? sky[1] : "#10131f");
    fog.color.set(sketch ? paper : sky ? sky[1] : "#10131f");
    const haze = sketch ? 0.5 : world.haze;
    fog.near = 60 * (1 - haze) ** 2 + 2;
    fog.far = FAR * (1.2 - 1.12 * haze);
    if (sky) {
      back(`sky ${sky}`, () => new THREE.Mesh(skyDome(THREE, sky, FAR), flat({ vertexColors: true, side: THREE.BackSide, depthWrite: false }))).renderOrder = -3;
      if (world.stars > 0) back(`stars ${world.stars}`, () => new THREE.Mesh(starField(THREE, world.stars, FAR), flat({ vertexColors: true, side: THREE.DoubleSide, depthWrite: false }))).renderOrder = -2;
      if (world.disc && world.sun) back("sun", () => new THREE.Mesh(new THREE.SphereGeometry(FAR * 0.035, 32, 20), flat({ color: 0xfff4d2 }))).position.copy(sun).multiplyScalar(FAR * 0.9);
    }
    if (world.water) {
      const { color, level } = world.water;
      const sea = back(`sea ${color}`, () => {
        const mesh = new THREE.Mesh(new THREE.CircleGeometry(FAR, 64), new THREE.MeshBasicMaterial({ color: 0xffffff, map: ripples }));
        mesh.rotation.x = -Math.PI / 2;
        // The marks are light on dark; the sea's own colour is added to them in the shader.
        const water = mesh.material as Three.MeshBasicMaterial;
        water.userData.tone = { value: new THREE.Color(color) };
        water.userData.lit = { value: new THREE.Color(1, 1, 1) };
        water.userData.drift = { value: 0 };
        water.userData.sketch = ink.sketch;
        water.onBeforeCompile = (shader) => {
          Object.assign(shader.uniforms, { seaTone: water.userData.tone, seaLit: water.userData.lit, seaDrift: water.userData.drift, inkSketch: ink.sketch });
          shader.vertexShader = `varying vec3 seaPlace;\n${shader.vertexShader}`.replace("#include <begin_vertex>", "#include <begin_vertex>\n seaPlace = ( modelMatrix * vec4( position, 1.0 ) ).xyz;");
          shader.fragmentShader = `varying vec3 seaPlace;\nuniform vec3 seaTone;\nuniform vec3 seaLit;\nuniform float seaDrift;\nuniform float inkSketch;\n${shader.fragmentShader}`.replace("#include <map_fragment>", `
            float seaFar = length( seaPlace - cameraPosition );
            float near_ = texture2D( map, seaPlace.xz * 0.11 + vec2( seaDrift * 0.03, seaDrift * 0.011 ) ).r;
            float wide_ = texture2D( map, seaPlace.zx * 0.027 + vec2( -seaDrift * 0.008, seaDrift * 0.012 ) ).r;
            float mark = near_ * smoothstep( 60.0, 12.0, seaFar ) + wide_ * smoothstep( 260.0, 50.0, seaFar ) * 0.9;
            vec3 seaColour = mix( seaTone, seaLit, clamp( mark, 0.0, 1.0 ) * 0.42 );
            diffuseColor.rgb = mix( seaColour, vec3( 0.93 - 0.35 * clamp( mark, 0.0, 1.0 ) ), inkSketch );`);
        };
        return mesh;
      });
      sea.position.y = level;
      const data = ((sea as Three.Mesh).material as Three.MeshBasicMaterial).userData;
      data.lit.value.set(lit).multiplyScalar(Math.max(0.25, world.light * valueAt(shot.light, at)[0]));
      data.drift.value = at;
    }
  };

  const film3d = (index: number, shot: FilmShot, at: number, sketch: boolean) => {
    const acted = film.twos ? Math.floor(at * TWOS + 1e-4) / TWOS : at;
    const eye = shot.camera, shake = eye.shake;
    const wander = (seed: number) => Math.sin(at * 19 * (1 + seed * 0.13) + seed) * 0.6 + Math.sin(at * 31 + seed * 5) * 0.4;
    const from = valueAt(eye.from, at, eye.ease), to = valueAt(eye.to, at, eye.ease), zoom = valueAt(eye.zoom, at, eye.ease)[0], roll = valueAt(eye.roll, at, eye.ease)[0];
    const now = [index, acted, from, to, zoom, roll, shake ? at : 0, valueAt(shot.light, at)[0].toFixed(3), sketch, width].join();
    if (now === shown) return;
    shown = now;
    pose(shot, acted);
    light(shot, acted, sketch);
    camera.position.set(from[0], from[1], from[2]);
    camera.up.set(0, 1, 0);
    camera.lookAt(to[0], to[1], to[2]);
    const spread = Math.tan(degrees(zoom / 2));
    if (shake) { camera.rotateX(wander(1) * shake * 0.03 * spread * 3); camera.rotateY(wander(2) * shake * 0.03 * spread * 3); }
    if (roll) camera.rotateZ(degrees(roll));
    camera.fov = zoom;
    camera.updateProjectionMatrix();
    const away = Math.hypot(from[0] - to[0], from[1] - to[1], from[2] - to[2]);
    // Lines are drawn on the picture, so they are as thick far away as near; only a very wide view thins them.
    ink.width.value = 2 * spread * (sketch ? 0.0024 : 0.0025) * Math.min(1, 7 / Math.max(1, away * spread * 2));
    ink.push.value = Math.min(0.012, away * 0.0026);
    renderer.render(scene, camera);
    const paint = base.getContext("2d")!;
    paint.globalCompositeOperation = "source-over";
    paint.globalAlpha = 1;
    paint.drawImage(renderer.domElement, 0, 0);
    if (film.glow > 0 && !sketch) {
      // Bright places spill a soft light over their neighbours, as through a filter on the lens.
      const blur = small.getContext("2d")!;
      blur.globalCompositeOperation = "copy";
      blur.imageSmoothingQuality = "high";
      blur.drawImage(base, 0, 0, small.width, small.height);
      blur.globalCompositeOperation = "multiply";
      blur.drawImage(small, 0, 0);
      blur.globalCompositeOperation = "source-over";
      blur.globalAlpha = 0.34;
      for (const [dx, dy] of [[1, 0], [-1, 0], [0, 1], [0, -1], [2, 1], [-2, -1], [1, -2], [-1, 2], [3, 0], [-3, 0], [0, 3], [0, -3]]) blur.drawImage(small, dx, dy);
      blur.globalAlpha = 1;
      paint.globalCompositeOperation = "screen";
      paint.globalAlpha = film.glow;
      paint.imageSmoothingEnabled = true;
      paint.imageSmoothingQuality = "high";
      paint.drawImage(small, 0, 0, width, height);
      paint.globalCompositeOperation = "source-over";
      paint.globalAlpha = 1;
    }
  };

  /** One moment's picture without its words or its cut. */
  const picture = (index: number, at: number, look: FilmLook) => {
    const shot = film.shots[index];
    film3d(index, shot, at, look.sketch);
    pen.globalCompositeOperation = "source-over";
    pen.globalAlpha = 1;
    pen.drawImage(base, 0, 0);
    if (!look.sketch) layEffects(pen, width, height, shot, at);
  };

  const project = (who: string): [number, number] | null => {
    const player = players.get(who);
    if (!player?.built.group.visible) return null;
    const joint = [...player.built.joints].find(([, item]) => item.children.some((solid) => solid.children.some((child) => child.name === "face")))?.[1] ?? player.built.group;
    const place = joint.getWorldPosition(new THREE.Vector3()).project(camera);
    return place.z > 1 ? null : [(place.x + 1) / 2, (1 - place.y) / 2];
  };

  return {
    canvas, triangles,
    size: (w, h) => {
      if (w === width && h === height) return;
      width = w; height = h; shown = ""; heldFor = -1;
      renderer.setSize(w, h, false);
      camera.aspect = w / h;
      for (const each of [canvas, base, held]) { each.width = w; each.height = h; }
      small.width = Math.max(2, Math.round((320 * w) / h / (16 / 9)));
      small.height = 180;
    },
    draw: (time, look) => {
      const now = shotAt(film, time);
      if (!now || !width) return;
      const { index, shot, at } = now;
      const cutting = (shot.cut === "dissolve" || shot.cut === "wipe") && index > 0 && at < shot.cutSeconds;
      if (cutting && heldFor !== index) {
        // The shot before, held on its last drawing while this one comes over it.
        const before = film.shots[index - 1];
        picture(index - 1, before.seconds, look);
        held.getContext("2d")!.drawImage(canvas, 0, 0);
        heldFor = index;
      }
      picture(index, at, look);
      const share = shot.cutSeconds ? Math.min(1, at / shot.cutSeconds) : 1;
      if (cutting && shot.cut === "dissolve") { pen.globalAlpha = 1 - share; pen.drawImage(held, 0, 0); pen.globalAlpha = 1; }
      if (cutting && shot.cut === "wipe") {
        const lean = height * 0.35, edge = (width + lean) * share;
        pen.save();
        pen.beginPath();
        pen.moveTo(edge, 0); pen.lineTo(width, 0); pen.lineTo(width, height); pen.lineTo(edge - lean, height);
        pen.clip();
        pen.drawImage(held, 0, 0);
        pen.restore();
        pen.fillStyle = "#ffffff";
        const thick = height * 0.02 * (1 - share);
        pen.beginPath(); pen.moveTo(edge - thick, 0); pen.lineTo(edge + thick, 0); pen.lineTo(edge - lean + thick, height); pen.lineTo(edge - lean - thick, height); pen.fill();
      }
      if ((shot.cut === "black" || shot.cut === "white") && share < 1) { pen.fillStyle = shot.cut === "black" ? `rgba(4,5,12,${1 - share})` : `rgba(255,253,244,${1 - share})`; pen.fillRect(0, 0, width, height); }
      if (look.words) layWords(pen, width, height, film, shot, at, project);
      if (look.sketch) {
        pen.fillStyle = "rgba(20,24,40,0.72)";
        pen.font = `600 ${Math.round(height * 0.026)}px ui-monospace, Menlo, Consolas, monospace`;
        pen.textAlign = "left"; pen.textBaseline = "top";
        pen.fillText(`${String(index + 1).padStart(2, "0")}  ${shot.title}   ${at.toFixed(1)} / ${shot.seconds.toFixed(1)} s`, height * 0.03, height * 0.03);
      }
    },
    dispose: () => { for (const cleanup of cleanups.splice(0).reverse()) cleanup(); },
  };
}

/** The marks a drawn sea is covered in: short bright strokes, thinner at their ends, that repeat without a seam. */
function waveMarks(): HTMLCanvasElement {
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = 512;
  const pen = canvas.getContext("2d");
  if (!pen) return canvas;
  pen.fillStyle = "#000";
  pen.fillRect(0, 0, 512, 512);
  pen.fillStyle = "#fff";
  const spread = (n: number) => { const x = Math.sin(n * 78.233) * 43758.5453; return x - Math.floor(x); };
  for (let n = 0; n < 46; n += 1) {
    const x = spread(n + 1) * 512, y = spread(n * 1.7 + 3) * 512, long = 22 + 70 * spread(n * 2.9), thick = 1.4 + 3.4 * spread(n * 3.3);
    pen.globalAlpha = 0.45 + 0.55 * spread(n * 4.1);
    for (const dx of [-512, 0, 512]) for (const dy of [-512, 0, 512]) {
      pen.beginPath();
      pen.moveTo(x - long + dx, y + dy);
      pen.quadraticCurveTo(x + dx, y - thick * 2.4 + dy, x + long + dx, y + dy);
      pen.quadraticCurveTo(x + dx, y - thick * 0.4 + dy, x - long + dx, y + dy);
      pen.fill();
    }
  }
  return canvas;
}
