#!/bin/sh
# Usage: sh scripts/move-local-ai.sh move|restore MODEL FOLDER [--apply]
# The CLI validates arguments and previews unless --apply is supplied.
exec consilium model-archive "$@"
