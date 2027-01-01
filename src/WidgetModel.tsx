import { useEffect, useRef, useState, type MutableRefObject } from "react";
import { FACE_MOODS, type FaceMood, type ModelClip, type ModelData } from "./genui.mjs";
import { modelPng } from "./diagram-hud.mjs";
import { RESTING } from "./anime-face";
import { blinkAt } from "./film-plan.mjs";
import { eventsBetween, musicSeconds, musicWav, scheduleMusic, scheduleSound, soundWav } from "./model-audio.mjs";
import { buildModel, clipOf, degrees, drawnLight, makeInk, rippleCanvas, skyDome, starField } from "./model-build";
import { prepareSurfaces } from "./model-surfaces";
import { soundOut } from "./sound-out";
import { canEncode, encodeVideo, recordScreen, VIDEO_FPS, VIDEO_STOPPED, type MadeVideo } from "./video-encode";
import { VIDEO_SIZES, type VideoSize } from "./video-sizes";

/** What a model can be saved as, made when asked for. */
export interface ModelExports {
  stl(): Promise<string>;
  obj(): Promise<string>;
  /** glTF 2.0 as text, with the joints, the materials and every animation: what a game engine opens. */
  gltf(): Promise<string>;
  /** A video of every animation in turn, with its sounds and the music, at the size asked for. */
  video(size: VideoSize, progress: (done: number, of: number) => void): Promise<MadeVideo>;
}

const SPEEDS = [0.25, 0.5, 1, 2];
/** A recording shows each animation for about this long, and never runs past the limit. */
const SHOW_SECONDS = 4;
const VIDEO_LIMIT_SECONDS = 90;

interface Rig {
  snapshot(current: ModelData): string;
  play(clip: string | null): void;
  setPaused(paused: boolean): void;
  setSpeed(speed: number): void;
  setWireframe(on: boolean): void;
  setTurning(on: boolean): void;
  setCartoon(on: boolean): void;
  setSound(on: boolean): void;
  setMusic(on: boolean): void;
  playSound(id: string): void;
  /** Wraps a picture the person chose over the model's patterned parts; null takes it off again. */
  setSkin(picture: HTMLCanvasElement | null): void;
  setMood(mood: FaceMood): void;
}

/**
 * The colour a card is drawn on, for a video's background and for haze with no sky. The page gives
 * it in whatever notation the theme used, so a dot of it is painted and read back as plain red,
 * green and blue; a see-through colour is laid over the dark default.
 */
function paperOf(element: Element) {
  const dot = document.createElement("canvas");
  dot.width = dot.height = 1;
  const pen = dot.getContext("2d", { willReadFrequently: true });
  if (!pen) return "#0e141b";
  pen.fillStyle = "#0e141b";
  pen.fillRect(0, 0, 1, 1);
  pen.fillStyle = getComputedStyle(element.closest(".genui-canvas") ?? element).backgroundColor;
  pen.fillRect(0, 0, 1, 1);
  const [red, green, blue] = pen.getImageData(0, 0, 1, 1).data;
  return `rgb(${red}, ${green}, ${blue})`;
}

/** What the person left switched on for a pinned card, by its id, for as long as the app is open. */
const listening = new Map<string, { sound: boolean; music: boolean }>();

/**
 * A 3D object drawn from a model widget's parts: drag to turn it, scroll to zoom. The parts are
 * checked numbers (genui.mjs); this file turns each one into a solid, hangs it from its parent,
 * and plays the model's animations, sounds and music. Nothing is loaded from the network or from
 * a file: a surface pattern is drawn here and a sound is made here. The scene exists only while
 * the card is on screen, so a long chat with many models never holds more than a few graphics
 * contexts, and it is drawn again only while something moves.
 */
export default function WidgetModel({ data, remember, exports, saveFile, sendSnapshot }: {
  data: ModelData;
  sendSnapshot?: (png: string) => void;
  /** A pinned card's id: its Sound and Music switches are kept when a newer version takes its place. */
  remember?: string;
  exports: MutableRefObject<ModelExports | null>;
  /** Saves a file the card made: a download in a browser, a save dialog in the app. */
  saveFile: (filename: string, kind: string, blob: Blob) => void;
}) {
  const host = useRef<HTMLDivElement>(null);
  const rig = useRef<Rig | null>(null);
  const [visible, setVisible] = useState(false);
  const inView = useRef(false);
  const filmingNow = useRef(false);
  const [error, setError] = useState<string | null>(null);
  const [snapshotError, setSnapshotError] = useState("");
  const [triangles, setTriangles] = useState(0);
  const [clip, setClip] = useState<string | null>(data.animations[0]?.id ?? null);
  const [paused, setPaused] = useState(false);
  const [speed, setSpeed] = useState(1);
  const [wireframe, setWireframe] = useState(false);
  const [turning, setTurning] = useState(false);
  const [cartoon, setCartoon] = useState(data.style !== "realistic");
  const anime = data.style === "anime";
  const [mood, setMood] = useState<FaceMood>("neutral");
  const [sound, setSound] = useState(() => (remember ? listening.get(remember)?.sound ?? false : false));
  const [music, setMusic] = useState(() => (remember ? listening.get(remember)?.music ?? false : false));
  useEffect(() => { if (remember) listening.set(remember, { sound, music }); }, [remember, sound, music]);
  const [saved, setSaved] = useState("");
  // What the buttons say, for a scene that is built after they were pressed.
  // A picture the person chose to wrap over the model. It is kept in memory for this card only:
  // the model's own data never holds a file or an address.
  const skin = useRef<HTMLCanvasElement | null>(null);
  const [skinName, setSkinName] = useState("");
  const chooser = useRef<HTMLInputElement>(null);
  const chooseSkin = async (file: File | undefined) => {
    if (!file) return;
    try {
      const picture = await createImageBitmap(file);
      const scale = Math.min(1, 2048 / Math.max(picture.width, picture.height));
      const canvas = document.createElement("canvas");
      canvas.width = Math.max(1, Math.round(picture.width * scale));
      canvas.height = Math.max(1, Math.round(picture.height * scale));
      canvas.getContext("2d")?.drawImage(picture, 0, 0, canvas.width, canvas.height);
      picture.close();
      skin.current = canvas;
      setSkinName(file.name);
      rig.current?.setSkin(canvas);
    } catch {
      setSkinName("");
    }
  };
  const wanted = useRef({ clip, paused, speed, wireframe, turning, cartoon, sound, music, mood });
  wanted.current = { clip, paused, speed, wireframe, turning, cartoon, sound, music, mood };

  useEffect(() => {
    const element = host.current;
    if (!element) return;
    const observer = new IntersectionObserver(([entry]) => {
      inView.current = entry.isIntersecting;
      if (entry.isIntersecting || !filmingNow.current) setVisible(entry.isIntersecting);
    }, { rootMargin: "200px" });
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
        if (!disposed && !element.firstChild) element.textContent = "Painting…";
        const surfaces = await prepareSurfaces([data], () => !disposed);
        if (disposed) return;
        const renderer = new THREE.WebGLRenderer({ antialias: true, alpha: true });
        renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 2));
        renderer.outputColorSpace = THREE.SRGBColorSpace;
        element.replaceChildren(renderer.domElement);
        const scene = new THREE.Scene();
        const camera = new THREE.PerspectiveCamera(42, 1, 0.01, 100_000);
        const world = data.scene;
        const bright = world?.light ?? 1;
        const fill = new THREE.HemisphereLight(world?.sky ? world.sky[0] : 0xffffff, world?.sky ? 0x8a7a5c : 0x334455, (world ? 1.5 : 2.2) * bright);
        scene.add(fill);
        const key = new THREE.DirectionalLight(world ? world.sunColor || 0xfff2dc : 0xffffff, (world ? 3.4 : 2.8) * bright);
        key.position.set(4, 7, 5);
        scene.add(key);
        if (world) {
          renderer.toneMapping = THREE.ACESFilmicToneMapping;
          renderer.toneMappingExposure = 1.05;
        }
        const controls = new OrbitControls(camera, renderer.domElement);
        controls.autoRotateSpeed = 1.6;
        // A browser engine keeps only so many 3D drawings alive and drops the oldest past that, which
        // could be the pinned card: a scene taken down gives its place back at once.
        cleanups.push(() => controls.dispose(), () => { key.shadow.map?.dispose(); renderer.forceContextLoss(); renderer.dispose(); }, () => element.replaceChildren());

        // The solids and their joints, and in the anime look the ink they are drawn with.
        const ink = makeInk(THREE);
        const built = buildModel(THREE, data, cleanups, data.style === "anime" ? "anime" : "cartoon", surfaces, ink);
        const { group, joints, materials, toons, skinned } = built;
        scene.add(group);
        setTriangles(built.triangles);

        group.updateMatrixWorld(true);
        // The view is framed on the model, not on the world around it.
        const bounds = new THREE.Box3();
        const own = data.parts.filter((part) => !part.scenery);
        for (const part of own.length ? own : data.parts) bounds.expandByObject(joints.get(part.id)!.children[0]);
        const extent = bounds.getSize(new THREE.Vector3());
        const centre = bounds.getCenter(new THREE.Vector3());
        const radius = Math.max(extent.x, extent.y, extent.z, 0.001);
        camera.near = radius / 1000;
        camera.far = radius * 100;
        camera.position.set(centre.x + radius * 1.5, centre.y + radius * 1.1, centre.z + radius * 1.9);
        controls.target.copy(centre);
        if (data.camera) {
          camera.position.set(...data.camera.from);
          controls.target.set(...data.camera.to);
        }
        controls.update();
        built.line(radius * 0.006);
        const far = radius * 60;
        let sea: InstanceType<typeof THREE.CanvasTexture> | null = null;
        if (world) {
          camera.far = radius * 200;
          const sun = new THREE.Vector3(...(world.sun ?? [4, 7, 5])).normalize();
          key.position.copy(centre).addScaledVector(sun, radius * 6);
          key.target.position.copy(centre);
          scene.add(key.target);
          if (world.shadows) {
            renderer.shadowMap.enabled = true;
            renderer.shadowMap.type = THREE.PCFSoftShadowMap;
            key.castShadow = true;
            key.shadow.mapSize.set(2048, 2048);
            const reach = radius * 2.2;
            Object.assign(key.shadow.camera, { left: -reach, right: reach, top: reach, bottom: -reach, near: radius * 0.1, far: radius * 14 });
            key.shadow.camera.updateProjectionMatrix();
            key.shadow.bias = -0.0005;
            key.shadow.normalBias = radius * 0.004;
          }
          if (world.sky) {
            const dome = skyDome(THREE, world.sky, far);
            const paint = new THREE.MeshBasicMaterial({ vertexColors: true, side: THREE.BackSide, fog: false, depthWrite: false, toneMapped: false });
            const sky = new THREE.Mesh(dome, paint);
            sky.position.copy(centre);
            const disc = new THREE.Mesh(new THREE.SphereGeometry(far * 0.035, 20, 12), new THREE.MeshBasicMaterial({ color: 0xfff4d2, fog: false, toneMapped: false }));
            disc.position.copy(centre).addScaledVector(sun, far * 0.92);
            scene.add(sky);
            if (world.disc) scene.add(disc);
            if (world.stars > 0) {
              const stars = new THREE.Mesh(starField(THREE, world.stars, far), new THREE.MeshBasicMaterial({ vertexColors: true, side: THREE.DoubleSide, fog: false, depthWrite: false, toneMapped: false }));
              stars.position.copy(centre);
              scene.add(stars);
              cleanups.push(() => stars.geometry.dispose(), () => stars.material.dispose());
            }
            // The sky also lights the model and shows in what is glossy: eyes, teeth, the sea.
            const around = new THREE.Scene();
            around.add(new THREE.Mesh(dome, paint), new THREE.Mesh(disc.geometry, disc.material));
            around.children[1].position.copy(sun).multiplyScalar(far * 0.92);
            const baker = new THREE.PMREMGenerator(renderer);
            const lit = baker.fromScene(around, 0, radius * 0.1, far * 2);
            scene.environment = lit.texture;
            scene.environmentIntensity = 0.7;
            fill.intensity *= 0.45;
            cleanups.push(() => lit.dispose(), () => baker.dispose());
            cleanups.push(() => dome.dispose(), () => paint.dispose(), () => disc.geometry.dispose(), () => (disc.material as { dispose(): void }).dispose());
            if (world.haze > 0) scene.fog = new THREE.Fog(world.sky[1], radius * (10 - 7 * world.haze), far * (1.1 - 0.6 * world.haze));
          } else if (world.haze > 0) {
            // No sky to fade into: the distance fades into the colour the card is drawn on.
            scene.fog = new THREE.Fog(new THREE.Color(paperOf(element)), radius * (10 - 7 * world.haze), far * (1.1 - 0.6 * world.haze));
          }
          if (world.water) {
            sea = new THREE.CanvasTexture(rippleCanvas());
            sea.wrapS = sea.wrapT = THREE.RepeatWrapping;
            sea.repeat.set(far / radius, far / radius);
            const surface = new THREE.MeshStandardMaterial({ color: world.water.color, roughness: 0.1, metalness: 0.45, bumpMap: sea, bumpScale: 1.6, transparent: true, opacity: 0.94 });
            const plane = new THREE.Mesh(new THREE.CircleGeometry(far, 48), surface);
            plane.rotation.x = -Math.PI / 2;
            plane.position.set(centre.x, world.water.level, centre.z);
            plane.receiveShadow = true;
            scene.add(plane);
            const ripples = sea;
            cleanups.push(() => plane.geometry.dispose(), () => surface.dispose(), () => ripples.dispose());
          }
        }
        if (data.ground) {
          const grid = new THREE.GridHelper(radius * 4, 16, 0x5c7080, 0x33414d);
          grid.position.set(centre.x, bounds.min.y, centre.z);
          (grid.material as { transparent: boolean; opacity: number }).transparent = true;
          (grid.material as { transparent: boolean; opacity: number }).opacity = 0.55;
          scene.add(grid);
          cleanups.push(() => grid.dispose());
        }

        // Animations: every key is a turn in degrees or a place, at a time in seconds.
        const mixer = new THREE.AnimationMixer(group);
        const clips = new Map<string, { clip: ModelClip; made: InstanceType<typeof THREE.AnimationClip> }>();
        for (const clipData of data.animations) {
          clips.set(clipData.id, { clip: clipData, made: clipOf(THREE, clipData, joints) });
        }
        cleanups.push(() => mixer.stopAllAction());

        // Sound: made when asked for, and only after a click, since a page may not start sound by itself.
        const skins: { dispose(): void }[] = [];
        cleanups.push(() => { for (const texture of skins.splice(0)) texture.dispose(); });
        let master: GainNode | null = null;
        let musicBus: GainNode | null = null;
        let musicUntil = 0;
        let musicTimer = 0;
        // A page that keeps a list under this name is told each sound as it starts, so a recording
        // of the screen, which hears nothing, can be given the same sound afterwards.
        const noted = (kind: string, name = "") => {
          (window as unknown as { __consiliumSoundLog?: object[] }).__consiliumSoundLog?.push({ at: performance.now(), kind, name });
        };
        const hear = () => {
          const audio = soundOut();
          if (!master || master.context !== audio) {
            master = audio.createGain();
            master.gain.value = 0.8;
            master.connect(audio.destination);
          }
          return { audio, master };
        };
        const byId = new Map(data.sounds.map((item) => [item.id, item]));
        const fire = (id: string) => {
          const item = byId.get(id);
          if (!item) return;
          const live = hear();
          noted("sound", id);
          scheduleSound(live.audio, live.master, item, live.audio.currentTime + 0.01);
        };
        // The music is scheduled a loop ahead, so it never gaps while the page is busy.
        const keepMusic = () => {
          if (!data.music) return;
          const live = hear();
          if (!musicBus) { musicBus = live.audio.createGain(); musicBus.connect(live.master); }
          if (musicUntil < live.audio.currentTime) musicUntil = live.audio.currentTime + 0.05;
          while (musicUntil < live.audio.currentTime + 1.5) musicUntil = scheduleMusic(live.audio, musicBus, data.music, musicUntil);
        };
        const stopMusic = () => {
          if (musicTimer) noted("music-off");
          window.clearInterval(musicTimer);
          musicTimer = 0;
          musicUntil = 0;
          // What is already scheduled is cut by taking the music's own line out; a sound effect plays on.
          if (musicBus) { musicBus.disconnect(); musicBus = null; }
        };
        const startMusic = () => {
          if (!data.music || musicTimer) return;
          noted("music-on");
          keepMusic();
          musicTimer = window.setInterval(keepMusic, 400);
        };
        cleanups.push(() => { master?.disconnect(); master = null; });
        cleanups.push(stopMusic);

        // Drawn only while something moves: a still model costs nothing.
        let action: ReturnType<typeof mixer.clipAction> | null = null;
        let playing: ModelClip | null = null;
        let played = 0;
        let soundOn = false;
        let frame = 0;
        let last = 0;
        let capturing = false;
        let offline = false;
        let seconds = 0;
        // The anime look has two tones and no more: what the light reaches, and what it does not.
        const plain = { key: key.color.clone(), keyLight: key.intensity, fill: fill.color.clone(), ground: fill.groundColor.clone(), fillLight: fill.intensity, tone: renderer.toneMapping };
        const lights = (drawn: boolean) => {
          if (data.style !== "anime") return;
          renderer.toneMapping = drawn ? THREE.NoToneMapping : plain.tone;
          if (drawn) return drawnLight(THREE, key, fill, world?.sunColor || "#fff6e6", world?.shade || "#a99bc6", bright, ink);
          key.color.copy(plain.key); key.intensity = plain.keyLight;
          fill.color.copy(plain.fill); fill.groundColor.copy(plain.ground); fill.intensity = plain.fillLight;
        };
        let face: FaceMood = wanted.current.mood;
        const draw = () => {
          if (sea) sea.offset.set(seconds * 0.012, seconds * 0.02);
          const away = camera.position.distanceTo(controls.target);
          ink.width.value = 2 * Math.tan(degrees(camera.fov / 2)) * 0.0025 * Math.min(1, 7 / away);
          ink.push.value = Math.min(0.012 * Math.max(1, radius), away * 0.0026);
          if (built.hasFace) built.face({ ...RESTING, mood: face, was: face, blink: moving() ? blinkAt(1, seconds) : 0 });
          renderer.render(scene, camera);
        };
        const moving = () => capturing || controls.autoRotate || Boolean(action && !action.paused && action.isRunning());
        const tick = (now: number) => {
          frame = 0;
          if (offline) return;
          const step = Math.min(0.1, last ? (now - last) / 1000 : 0);
          last = now;
          seconds += step;
          if (action && playing && !action.paused) {
            const before = played;
            mixer.update(step);
            played += step * mixer.timeScale;
            if (soundOn) for (const event of eventsBetween(playing, before, played)) fire(event.sound);
          }
          if (controls.autoRotate) controls.update();
          draw();
          if (moving()) frame = requestAnimationFrame(tick);
          else last = 0;
        };
        const wake = () => { if (!frame && moving()) frame = requestAnimationFrame(tick); else if (!frame) draw(); };
        cleanups.push(() => cancelAnimationFrame(frame));
        const play = (id: string | null) => {
          const next = id ? clips.get(id) : undefined;
          const before = action;
          playing = next?.clip ?? null;
          played = 0;
          if (!next) {
            mixer.stopAllAction();
            action = null;
            return wake();
          }
          action = mixer.clipAction(next.made);
          action.reset();
          action.setLoop(next.clip.loop ? THREE.LoopRepeat : THREE.LoopOnce, Infinity);
          action.clampWhenFinished = true;
          action.play();
          if (before && before !== action) action.crossFadeFrom(before, 0.25, false);
          wake();
        };
        const resize = () => {
          if (capturing) return;
          const width = Math.max(1, element.clientWidth);
          const height = Math.max(1, element.clientHeight);
          renderer.setSize(width, height, false);
          camera.aspect = width / height;
          camera.updateProjectionMatrix();
          draw();
        };
        controls.addEventListener("change", () => { if (!frame) draw(); });
        const sized = new ResizeObserver(resize);
        sized.observe(element);
        cleanups.push(() => sized.disconnect());
        resize();

        let exporting = 0;
        rig.current = {
          snapshot: (current) => {
            if (disposed || data !== current || !element.isConnected || !element.clientWidth || !element.clientHeight || renderer.getContext().isContextLost()) {
              throw new Error("Wait for the current model to render before sending a snapshot.");
            }
            if (skin.current || skins.length) throw new Error("Remove the skin image before sending a snapshot.");
            if (filmingNow.current || exporting) throw new Error("Wait for the export to finish before sending a snapshot.");
            const background = paperOf(element);
            // Capture this pose and camera without stepping the animation or recording audio.
            draw();
            return modelPng(renderer.domElement, background);
          },
          play,
          setPaused: (on) => { if (action) action.paused = on; wake(); },
          setSpeed: (value) => { mixer.timeScale = value; },
          setWireframe: (on) => { for (const material of [...materials, ...toons]) material.wireframe = on; wake(); },
          setCartoon: (on) => {
            built.draw(on);
            lights(on);
            wake();
          },
          setMood: (next) => { face = next; wake(); },
          setTurning: (on) => { controls.autoRotate = on; wake(); },
          setSound: (on) => { soundOn = on; if (on) hear(); },
          setMusic: (on) => (on ? startMusic() : stopMusic()),
          playSound: fire,
          setSkin: (picture) => {
            for (const texture of skins.splice(0)) texture.dispose();
            skinned.forEach((entry, index) => {
              let map = entry.map;
              if (picture) {
                const texture = new THREE.CanvasTexture(picture);
                texture.colorSpace = THREE.SRGBColorSpace;
                texture.wrapS = texture.wrapT = THREE.RepeatWrapping;
                texture.anisotropy = 8;
                texture.repeat.set(entry.tiles, entry.tiles);
                skins.push(texture);
                map = texture;
              }
              entry.material.map = map;
              // A photograph brings its own detail: the drawn pattern's relief would show through it.
              entry.material.bumpMap = picture ? null : entry.relief;
              entry.material.needsUpdate = true;
              toons[materials.indexOf(entry.material as never)].map = map as never;
              toons[materials.indexOf(entry.material as never)].needsUpdate = true;
              void index;
            });
            wake();
          },
        };
        if (skin.current) rig.current.setSkin(skin.current);
        cleanups.push(() => { rig.current = null; });
        const now = wanted.current;
        mixer.timeScale = now.speed;
        rig.current.setWireframe(now.wireframe);
        rig.current.setTurning(now.turning);
        rig.current.setCartoon(now.cartoon);
        // Switches left on by the version this card replaced: sound was already started by a click then.
        if (now.sound) rig.current.setSound(true);
        if (now.music && data.music) rig.current.setMusic(true);
        play(now.clip);
        if (action && now.paused) (action as { paused: boolean }).paused = true;

        // A recording: every animation in turn at a fixed size, with its sounds and the music,
        // over the colour the card is drawn on.
        // What a video shows: every animation in turn. A movement that plays once is shown whole;
        // one that loops, for whole turns of it.
        const showreel = () => {
          const list: (ModelClip | null)[] = data.animations.length ? data.animations : [null];
          // Each animation gets a few seconds: a loop whole turns of itself, a one-off its length
          // and a breath after. None gets more than its share of the limit, so a long one is cut.
          const share = VIDEO_LIMIT_SECONDS / list.length;
          const each = Math.min(SHOW_SECONDS, share);
          return list.map((item) => ({
            clip: item,
            seconds: Math.min(share, item ? (item.loop ? Math.max(1, Math.round(each / item.duration)) * item.duration : item.duration + 0.6) : each),
          }));
        };
        const filming = (size: VideoSize, on: boolean) => {
          capturing = on;
          if (on) {
            // A video has no page behind it, so without a sky it gets the colour the card is drawn on.
            if (!world?.sky) scene.background = new THREE.Color(paperOf(element));
            renderer.setPixelRatio(1);
            renderer.setSize(VIDEO_SIZES[size][0], VIDEO_SIZES[size][1], false);
            camera.aspect = VIDEO_SIZES[size][0] / VIDEO_SIZES[size][1];
            camera.updateProjectionMatrix();
            if (key.castShadow && size === "4K") { key.shadow.mapSize.set(4096, 4096); key.shadow.map?.dispose(); key.shadow.map = null; }
            return;
          }
          scene.background = null;
          if (key.castShadow) { key.shadow.mapSize.set(2048, 2048); key.shadow.map?.dispose(); key.shadow.map = null; }
          renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 2));
          if (!disposed) {
            resize();
            play(wanted.current.clip);
            if (action && wanted.current.paused) (action as { paused: boolean }).paused = true;
          }
        };

        // The careful way, where the browser engine can encode by itself: each frame is drawn and
        // encoded in its own time, so the video is smooth at any size on any computer, and the
        // sound is rendered beside it rather than recorded.
        const renderVideo = async (size: VideoSize, progress: (done: number, of: number) => void) => {
          const reel = showreel();
          const total = reel.reduce((sum, part) => sum + part.seconds, 0);
          const wasSpeed = mixer.timeScale;
          offline = true;
          filming(size, true);
          mixer.timeScale = 1;
          let part = -1, until = 0;
          try {
            return await encodeVideo({
              canvas: renderer.domElement, size, seconds: total, progress, alive: () => !disposed,
              frame: (now) => {
                if (now >= until - 1e-6 && part < reel.length - 1) {
                  part += 1;
                  until += reel[part].seconds;
                  play(reel[part].clip?.id ?? null);
                } else {
                  mixer.update(1 / VIDEO_FPS);
                }
                seconds += 1 / VIDEO_FPS;
                if (controls.autoRotate) controls.update(1 / VIDEO_FPS);
                draw();
              },
              ...(data.sounds.length > 0 || data.music ? { sound: (board: OfflineAudioContext, level: GainNode) => {
                if (data.music) for (let at = 0; at < total;) at = scheduleMusic(board, level, data.music, at);
                let from = 0;
                for (const piece of reel) {
                  if (piece.clip) for (const event of eventsBetween(piece.clip, 0, piece.seconds)) { const item = byId.get(event.sound); if (item) scheduleSound(board, level, item, from + event.at); }
                  from += piece.seconds;
                }
              } } : {}),
            });
          } finally {
            mixer.timeScale = wasSpeed;
            offline = false;
            filming(size, false);
            if (!disposed) wake();
          }
        };

        // The plain way, for an engine that cannot encode by itself: the screen is recorded while
        // the animations play. It is only as smooth as this computer can draw at that size.
        const recordVideo = async (size: VideoSize, progress: (done: number, of: number) => void) => {
          const live = hear();
          const tap = live.audio.createMediaStreamDestination();
          live.master.connect(tap);
          filming(size, true);
          const wasSound = soundOn;
          const hadMusic = Boolean(musicTimer);
          soundOn = true;
          startMusic();
          const reel = showreel();
          // Filmed at the speed it was made for, whatever the Speed box says.
          const speedWas = mixer.timeScale;
          mixer.timeScale = 1;
          try {
            return await recordScreen(renderer.domElement, tap.stream, size, async () => {
              for (const [index, piece] of reel.entries()) {
                if (disposed) break;
                progress(index, reel.length);
                play(piece.clip?.id ?? null);
                await new Promise<void>((resolve) => window.setTimeout(resolve, piece.seconds * 1000));
              }
              if (disposed) throw new Error(VIDEO_STOPPED);
            });
          } finally {
            mixer.timeScale = speedWas;
            live.master.disconnect(tap);
            soundOn = wasSound;
            if (!hadMusic) stopMusic();
            filming(size, false);
          }
        };
        const video: ModelExports["video"] = async (size, progress) => {
          const able = await canEncode(size);
          // The scene is kept while a video is made, even if its card scrolls out of sight.
          filmingNow.current = true;
          try {
            return await (able ? renderVideo(size, progress) : recordVideo(size, progress));
          } finally {
            filmingNow.current = false;
            if (!inView.current) setVisible(false);
          }
        };

        // A file holds the model itself, at rest and in its plain surfaces: not the world around
        // it, not the cartoon line, and not wherever an animation had reached.
        const still = async <T,>(make: () => T | Promise<T>): Promise<T> => {
          const was = action;
          // Stopping every animation also rewinds and unpauses the one playing: both are put back after.
          const at = was ? { time: was.time, paused: was.paused } : null;
          mixer.stopAllAction();
          const apart: { object: InstanceType<typeof THREE.Object3D>; parent: InstanceType<typeof THREE.Object3D> }[] = [];
          group.traverse((object) => { if (object.userData.skip && object.parent) apart.push({ object, parent: object.parent }); });
          for (const { object } of apart) object.removeFromParent();
          rig.current?.setCartoon(false);
          group.updateMatrixWorld(true);
          exporting++;
          try { return await make(); } finally {
            exporting--;
            for (const { object, parent } of apart) parent.add(object);
            rig.current?.setCartoon(wanted.current.cartoon);
            if (was && at) { was.play(); was.time = at.time; was.paused = at.paused; wake(); }
          }
        };
        exports.current = {
          stl: () => still(async () => new (await import("three/addons/exporters/STLExporter.js")).STLExporter().parse(group)),
          obj: () => still(async () => new (await import("three/addons/exporters/OBJExporter.js")).OBJExporter().parse(group)),
          gltf: () => still(async () => {
            const { GLTFExporter } = await import("three/addons/exporters/GLTFExporter.js");
            const made = await new GLTFExporter().parseAsync(group, { binary: false, animations: [...clips.values()].map((item) => item.made) });
            return JSON.stringify(made);
          }),
          video,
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

  const snapshot = () => {
    if (!sendSnapshot) return;
    try {
      if (!rig.current) throw new Error("Wait for the model to render before sending a snapshot.");
      sendSnapshot(rig.current.snapshot(data));
      setSnapshotError("");
    } catch (reason) {
      setSnapshotError(reason instanceof Error ? reason.message : "Could not prepare the snapshot.");
    }
  };

  const saveWav = async (name: string, make: () => Promise<Uint8Array>) => {
    try {
      const bytes = await make();
      saveFile(`${name}.wav`, "WAV sound", new Blob([bytes.buffer as ArrayBuffer], { type: "audio/wav" }));
      setSaved("");
    } catch {
      setSaved("That sound could not be made on this computer.");
    }
  };
  const stem = (text: string) => text.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "") || "sound";
  const count = data.animations.length;

  return (
    <div className="genui-model">
      <div ref={host} className="genui-model-view" role="img"
        aria-label={`3D model with ${data.parts.length} parts${count ? ` and ${count} animation${count === 1 ? "" : "s"}` : ""}. Drag to turn it, scroll to zoom.`} />
      {error && <div className="genui-error" role="alert">{error}</div>}
      {count > 0 && (
        <div className="genui-model-row" role="group" aria-label="Animations">
          {data.animations.map((item) => (
            <button key={item.id} type="button" className="btn small-btn" aria-pressed={clip === item.id}
              onClick={() => { setClip(item.id); setPaused(false); rig.current?.play(item.id); }}>{item.name}</button>
          ))}
          <button type="button" className="btn small-btn" aria-pressed={clip === null} data-chat-hint="Stand still, as the model was built."
            onClick={() => { setClip(null); rig.current?.play(null); }}>Rest</button>
          <button type="button" className="btn small-btn" disabled={clip === null} aria-label={paused ? "Play" : "Pause"}
            onClick={() => { setPaused(!paused); rig.current?.setPaused(!paused); }}>{paused ? "▶ Play" : "❚❚ Pause"}</button>
          <label className="genui-model-speed">
            Speed
            <select value={speed} onChange={(event) => { const value = Number(event.target.value); setSpeed(value); rig.current?.setSpeed(value); }}>
              {SPEEDS.map((value) => <option key={value} value={value}>{value}×</option>)}
            </select>
          </label>
        </div>
      )}
      {data.parts.some((part) => part.face) && (
        <div className="genui-model-row" role="group" aria-label="Expression">
          {FACE_MOODS.map((name) => (
            <button key={name} type="button" className="btn small-btn" aria-pressed={mood === name}
              onClick={() => { setMood(name); rig.current?.setMood(name); }}>{name[0].toUpperCase() + name.slice(1)}</button>
          ))}
        </div>
      )}
      <div className="genui-model-row" role="group" aria-label="View">
        <button type="button" className="btn small-btn" aria-pressed={wireframe} data-chat-hint="Show the triangles the model is made of."
          onClick={() => { setWireframe(!wireframe); rig.current?.setWireframe(!wireframe); }}>Wireframe</button>
        <button type="button" className="btn small-btn" aria-pressed={cartoon} data-chat-hint={anime ? "Draw it as anime: two tones, a hard light and coloured lines." : "Draw it as a cartoon: flat bands of light and a dark outline."}
          onClick={() => { setCartoon(!cartoon); rig.current?.setCartoon(!cartoon); }}>{anime ? "Anime" : "Cartoon"}</button>
        <button type="button" className="btn small-btn" aria-pressed={turning} data-chat-hint="Turn the model slowly, to see it from every side."
          onClick={() => { setTurning(!turning); rig.current?.setTurning(!turning); }}>Turn</button>
        {data.sounds.length > 0 && count > 0 && (
          <button type="button" className="btn small-btn" aria-pressed={sound} data-chat-hint="Play each animation's sounds as it moves."
            onClick={() => { setSound(!sound); rig.current?.setSound(!sound); }}>Sound</button>
        )}
        {data.music && (
          <button type="button" className="btn small-btn" aria-pressed={music} data-chat-hint={`Play the music${data.music.name ? `: ${data.music.name}` : ""}.`}
            onClick={() => { setMusic(!music); rig.current?.setMusic(!music); }}>Music</button>
        )}
        {data.parts.some((part) => !part.scenery && part.pattern !== "none") && (
          <>
            <input ref={chooser} type="file" accept="image/png,image/jpeg,image/webp" hidden
              onChange={(event) => { void chooseSkin(event.target.files?.[0]); event.target.value = ""; }} />
            <button type="button" className="btn small-btn" aria-pressed={Boolean(skinName)} title={skinName || undefined}
              data-chat-hint="Wrap a picture from this computer over the model's patterned parts. It is not sent to any AI."
              onClick={() => { if (skinName) { skin.current = null; setSkinName(""); rig.current?.setSkin(null); } else chooser.current?.click(); }}>
              {skinName ? "Remove skin image" : "Skin image"}
            </button>
          </>
        )}
        {sendSnapshot && visible && !error && triangles > 0 && (
          skinName ? <small>Remove the skin image to send a HUD snapshot.</small> :
            <button type="button" className="btn small-btn" onClick={snapshot}
              data-chat-hint="Send a still PNG of this view and the model title to Aurelia. The model file and sounds stay here.">Send snapshot to HUD</button>
        )}
        <span className="genui-model-facts">
          {triangles.toLocaleString()} triangles · {data.parts.length} parts{count ? ` · ${count} animation${count === 1 ? "" : "s"}` : ""}
        </span>
      </div>
      {sendSnapshot && snapshotError && <small role="status">{snapshotError}</small>}
      {(data.sounds.length > 0 || data.music) && (
        <details className="genui-model-sounds">
          <summary>Sounds{data.sounds.length ? ` (${data.sounds.length})` : ""}{data.music ? " and music" : ""}</summary>
          <ul>
            {data.sounds.map((item) => (
              <li key={item.id}>
                <span>{item.name} <small>{item.duration.toFixed(2)} s · {item.layers.map((layer) => layer.wave).join(" + ")}</small></span>
                <button type="button" className="btn small-btn" aria-label={`Play ${item.name}`} onClick={() => rig.current?.playSound(item.id)}>▶</button>
                <button type="button" className="btn small-btn" aria-label={`Save ${item.name} as a WAV file`} onClick={() => void saveWav(stem(item.name), () => soundWav(item))}>Save WAV</button>
              </li>
            ))}
            {data.music && (
              <li>
                <span>{data.music.name || "Music"} <small>{data.music.tempo} beats a minute · one loop is {musicSeconds(data.music).toFixed(1)} s</small></span>
                <button type="button" className="btn small-btn" aria-pressed={music} aria-label="Play the music" onClick={() => { setMusic(!music); rig.current?.setMusic(!music); }}>{music ? "■" : "▶"}</button>
                <button type="button" className="btn small-btn" aria-label="Save one loop of the music as a WAV file" onClick={() => void saveWav(stem(data.music?.name || "music"), () => musicWav(data.music!))}>Save WAV</button>
              </li>
            )}
          </ul>
        </details>
      )}
      {saved && <div className="genui-note" role="status">{saved}</div>}
      {data.note && <small>{data.note}</small>}
    </div>
  );
}
