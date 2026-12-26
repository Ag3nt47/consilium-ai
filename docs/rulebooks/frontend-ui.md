# Frontend, UI and design systems

Design tokens, components, accessibility, responsive layout, UI states, performance, theming and charts.
Keywords: ui, frontend, front end, css, component, react, design, layout, style, accessibility, a11y, responsive, mobile, dark mode, theme, chart, button, web page, webpage, web form, screen size, tailwind, html, .css, .tsx, .jsx, .vue, .svelte

## Checklist

- Colours, spacing, type sizes, radii and shadows come from the design tokens (CSS variables or Tailwind). No magic hex values.
- One clear type hierarchy, even spacing, and motion only where it explains a change. No generic template look.
- Small components with one job; pass data down and events up; no prop passed through more than two levels.
- Generated UI must match its schema exactly: valid props, valid children, escaped text.
- Semantic HTML first. Everything works with the keyboard, has a visible focus ring and an accessible name.
- Text contrast is at least 4.5:1 (3:1 for large text).
- Design for the narrow screen first; nothing overflows at 320 px wide.
- Every view that loads data handles four states: loading, empty, error (with a way to retry) and success.
- Reserve space for images and late content so the page does not jump.
- Colours are semantic pairs (surface and on-surface) so light and dark themes both work.

## Rules

### Design tokens

- **Do:** `color: var(--text-muted)`, `padding: var(--space-3)`, `rounded-md`.
- **Don't:** `color: #8a8a8a`, `padding: 13px`, a one-off shadow.
- **Do:** when a value is missing, add a token and use it; do not hard-code it once.
- **Why:** a token changes everywhere at once; a literal is found by nobody.

### A look of its own

- **Do:** pick one typeface pairing, a scale of sizes (for example 12, 14, 16, 20, 28) and one spacing unit, and hold to them.
- **Do:** give the page one focal point; let whitespace separate groups before lines and boxes do.
- **Don't:** centred card grids with gradient headers and an emoji per heading, unless the product looks like that.
- **Do:** animate what changed (150 to 250 ms) and respect `prefers-reduced-motion`.

### Components

- **Do:** build from small parts up (button, field, row, list, page). A component either holds state or displays; rarely both.
- **Do:** make inputs controlled (`value` and `onChange`) unless the form library says otherwise; say which in the props.
- **Do:** use composition (`<Tabs><Tab/></Tabs>`) or context where a prop would pass through components that do not use it.
- **Don't:** a component with more than about eight props, or a boolean prop per variant: use one `variant`.

### Generated and streamed UI

- **Do:** define each component's props as a schema (Zod or JSON Schema) and validate before rendering.
- **Do:** render a safe fallback for anything that fails validation.
- **Don't:** emit a tag, prop or child the schema does not list, or markup inside a text prop.

### Accessibility (WCAG AA)

- **Do:** `button` for actions, `a` for navigation, `label` for every input, headings in order, landmarks (`main`, `nav`).
- **Do:** keyboard: Tab reaches every control in a sensible order; Enter and Space activate; Escape closes; focus moves into a dialog and returns when it closes.
- **Do:** an `aria-label` where there is no visible text; `aria-live` for a status that changes.
- **Don't:** a `div` with `onClick`; remove the focus outline; convey meaning by colour alone.
- **Check:** unplug the mouse and do the task.

### Responsive layout

- **Do:** write the narrow layout first and add `min-width` breakpoints; use flexbox and grid with `minmax` and `gap`.
- **Do:** let text wrap; give long words `overflow-wrap: anywhere`; make tables scroll inside their container.
- **Don't:** fixed widths in pixels for containers; horizontal scrolling of the page.
- **Check:** 320, 768 and 1280 px wide.

### State and async UI

| State | Show |
|---|---|
| Loading | A skeleton of the same size as the content, or a spinner after 300 ms |
| Empty | What goes here and the action that fills it |
| Error | What failed in plain words and a Retry button; keep what the user typed |
| Success | The content; confirm a save without a blocking dialog |

- **Don't:** leave a button enabled while its request is in flight; show a blank area.

### Performance

- **Do:** lazy-load routes and anything below the first screen; give images `width`, `height` and a modern format.
- **Do:** memoise only where a profile shows repeated work.
- **Don't:** insert content above what the user is reading; ship a library for one function.
- **Targets:** largest paint under 2.5 s, layout shift under 0.1, response to input under 200 ms.

### Dark mode and theming

- **Do:** name colours by role: `--surface`, `--on-surface`, `--accent`, `--on-accent`, `--border`. Define each for every theme.
- **Don't:** `white` or `black` literals; an image with a baked-in white background.
- **Check:** every theme the app ships.

### Charts

- **Do:** a palette that survives colour blindness (vary lightness as well as hue); label axes with units; a tooltip with the exact value; a responsive container.
- **Do:** bars for comparison, lines for change over time.
- **Don't:** 3D charts, pies with more than five slices, two y-axes, a legend far from the lines it names.
