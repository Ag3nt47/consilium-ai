; A test picture for the GIMP adapter: a gradient with a ring, saved as a GIMP project, PNG and JPEG.
;
;   gimp-console -i -b - < gimp-poster.scm
;
; GIMP reads these lines as if they were typed. It writes harness_poster.xcf, .png and .jpg in
; the folder the command runs in. Written for GIMP 2.10; GIMP 3 saves with other arguments.

(define (harness-save image name)
  (gimp-file-save RUN-NONINTERACTIVE image (car (gimp-image-get-active-drawable image)) name name)
  (display (string-append (if (file-exists? name) "wrote " "DID NOT WRITE ") name))
  (newline))

(define (harness-poster width height)
  (let* ((image (car (gimp-image-new width height RGB)))
         (layer (car (gimp-layer-new image width height RGB-IMAGE "Background" 100 LAYER-MODE-NORMAL)))
         (ring (/ height 2)))
    (gimp-image-insert-layer image layer 0 0)
    (gimp-context-set-foreground '(32 64 128))
    (gimp-context-set-background '(240 160 48))
    (gimp-context-set-gradient-fg-bg-rgb)
    (gimp-drawable-edit-gradient-fill layer GRADIENT-LINEAR 0 FALSE 1 0 TRUE 0 0 0 height)
    (gimp-image-select-ellipse image CHANNEL-OP-REPLACE (/ (- width ring) 2) (/ (- height ring) 2) ring ring)
    (gimp-image-select-ellipse image CHANNEL-OP-SUBTRACT
      (/ (- width (/ ring 2)) 2) (/ (- height (/ ring 2)) 2) (/ ring 2) (/ ring 2))
    (gimp-context-set-foreground '(255 255 255))
    (gimp-drawable-edit-fill layer FILL-FOREGROUND)
    (gimp-selection-none image)
    (harness-save image "harness_poster.xcf")
    (harness-save image "harness_poster.png")
    (harness-save image "harness_poster.jpg")
    (gimp-image-delete image)))

(harness-poster 640 400)

; Without this line GIMP waits for more and never ends.
(gimp-quit 0)
