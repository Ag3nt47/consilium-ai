// Aurelia's Scene v1 contract, copied unchanged from the Aurelia repository:
// wire/scene/v1/schemas/scene.schema.json. Aurelia owns it. Do not edit it here: change it
// there, then copy it again with `node scripts/sync-aurelia-scene.mjs <path to Aurelia>`.
export default {
  "$schema": "https://json-schema.org/draft/2020-12/schema",
  "$id": "https://aurelia.local/wire/scene/v1/scene.schema.json",
  "title": "Aurelia Scene v1 message",
  "description": "One storyline message on the scene bus. Payloads carry meaning only: no colours, fonts, markup or script.",
  "oneOf": [
    {
      "$ref": "#/$defs/scene_spawn"
    },
    {
      "$ref": "#/$defs/sync_focus"
    },
    {
      "$ref": "#/$defs/scene_resolve"
    },
    {
      "$ref": "#/$defs/user_action"
    },
    {
      "$ref": "#/$defs/window_closed"
    }
  ],
  "$defs": {
    "id": {
      "type": "string",
      "pattern": "^[A-Za-z0-9][A-Za-z0-9._:-]{0,63}$"
    },
    "key": {
      "description": "Names one element inside a window: a chart tick, a row, an event, a pin. \"*\" is the whole window.",
      "type": "string",
      "minLength": 1,
      "maxLength": 96,
      "pattern": "^[^\\u0000-\\u001f\\u007f]+$"
    },
    "line": {
      "type": "string",
      "maxLength": 160,
      "pattern": "^[^\\u0000-\\u001f\\u007f]*$"
    },
    "label": {
      "type": "string",
      "minLength": 1,
      "maxLength": 160,
      "pattern": "^[^\\u0000-\\u001f\\u007f]+$"
    },
    "severity": {
      "enum": [
        "neutral",
        "info",
        "warning",
        "critical"
      ]
    },
    "cell": {
      "anyOf": [
        {
          "type": "string",
          "maxLength": 160,
          "pattern": "^[^\\u0000-\\u001f\\u007f]*$"
        },
        {
          "type": "number"
        },
        {
          "type": "null"
        }
      ]
    },
    "trace": {
      "type": "object",
      "required": [
        "label",
        "values"
      ],
      "properties": {
        "label": {
          "$ref": "#/$defs/label"
        },
        "values": {
          "type": "array",
          "minItems": 2,
          "maxItems": 240,
          "items": {
            "anyOf": [
              {
                "type": "number"
              },
              {
                "type": "null"
              }
            ]
          }
        },
        "style": {
          "enum": [
            "solid",
            "ghost",
            "dashed"
          ]
        }
      },
      "additionalProperties": false
    },
    "chart_diff": {
      "description": "Two traces on one axis. Keys are the x_axis labels. Both traces need one value per label.",
      "type": "object",
      "required": [
        "x_axis",
        "baseline",
        "current"
      ],
      "properties": {
        "x_axis": {
          "type": "array",
          "minItems": 2,
          "maxItems": 240,
          "items": {
            "$ref": "#/$defs/key"
          }
        },
        "unit": {
          "type": "string",
          "maxLength": 12,
          "pattern": "^[^\\u0000-\\u001f\\u007f]*$"
        },
        "baseline": {
          "$ref": "#/$defs/trace"
        },
        "current": {
          "$ref": "#/$defs/trace"
        },
        "threshold": {
          "type": "number"
        }
      },
      "additionalProperties": false
    },
    "split_diff": {
      "description": "A side-by-side A/B table. Keys are the row keys.",
      "type": "object",
      "required": [
        "left_label",
        "right_label",
        "rows"
      ],
      "properties": {
        "left_label": {
          "$ref": "#/$defs/label"
        },
        "right_label": {
          "$ref": "#/$defs/label"
        },
        "unit": {
          "type": "string",
          "maxLength": 12,
          "pattern": "^[^\\u0000-\\u001f\\u007f]*$"
        },
        "rows": {
          "type": "array",
          "minItems": 1,
          "maxItems": 60,
          "items": {
            "type": "object",
            "required": [
              "key",
              "label"
            ],
            "properties": {
              "key": {
                "$ref": "#/$defs/key"
              },
              "label": {
                "$ref": "#/$defs/label"
              },
              "left": {
                "$ref": "#/$defs/cell"
              },
              "right": {
                "$ref": "#/$defs/cell"
              },
              "change": {
                "enum": [
                  "same",
                  "changed",
                  "added",
                  "removed"
                ]
              }
            },
            "additionalProperties": false
          }
        }
      },
      "additionalProperties": false
    },
    "entity_card": {
      "description": "One contact, CVE, ticker, file, host or other named thing. Keys are the field keys.",
      "type": "object",
      "required": [
        "kind",
        "name"
      ],
      "properties": {
        "kind": {
          "enum": [
            "contact",
            "cve",
            "ticker",
            "file",
            "host",
            "service",
            "commit",
            "generic"
          ]
        },
        "name": {
          "$ref": "#/$defs/label"
        },
        "subtitle": {
          "$ref": "#/$defs/line"
        },
        "fields": {
          "type": "array",
          "maxItems": 24,
          "items": {
            "type": "object",
            "required": [
              "key",
              "label",
              "value"
            ],
            "properties": {
              "key": {
                "$ref": "#/$defs/key"
              },
              "label": {
                "$ref": "#/$defs/label"
              },
              "value": {
                "$ref": "#/$defs/cell"
              }
            },
            "additionalProperties": false
          }
        },
        "tags": {
          "type": "array",
          "maxItems": 8,
          "items": {
            "type": "string",
            "minLength": 1,
            "maxLength": 32,
            "pattern": "^[^\\u0000-\\u001f\\u007f]+$"
          }
        }
      },
      "additionalProperties": false
    },
    "timeline": {
      "description": "A chronology strip. Keys are the event ids.",
      "type": "object",
      "required": [
        "events"
      ],
      "properties": {
        "events": {
          "type": "array",
          "minItems": 1,
          "maxItems": 60,
          "items": {
            "type": "object",
            "required": [
              "id",
              "ts",
              "label"
            ],
            "properties": {
              "id": {
                "$ref": "#/$defs/key"
              },
              "ts": {
                "type": "string",
                "minLength": 1,
                "maxLength": 40,
                "pattern": "^[^\\u0000-\\u001f\\u007f]+$"
              },
              "label": {
                "$ref": "#/$defs/label"
              },
              "entity_ref": {
                "$ref": "#/$defs/key"
              },
              "severity": {
                "$ref": "#/$defs/severity"
              }
            },
            "additionalProperties": false
          }
        }
      },
      "additionalProperties": false
    },
    "map_pin": {
      "description": "Coordinates and their impact radius. Keys are the pin ids. The receiver draws them itself and loads no map tiles.",
      "type": "object",
      "required": [
        "pins"
      ],
      "properties": {
        "region": {
          "$ref": "#/$defs/line"
        },
        "pins": {
          "type": "array",
          "minItems": 1,
          "maxItems": 40,
          "items": {
            "type": "object",
            "required": [
              "id",
              "label",
              "lat",
              "lon"
            ],
            "properties": {
              "id": {
                "$ref": "#/$defs/key"
              },
              "label": {
                "$ref": "#/$defs/label"
              },
              "lat": {
                "type": "number",
                "minimum": -90,
                "maximum": 90
              },
              "lon": {
                "type": "number",
                "minimum": -180,
                "maximum": 180
              },
              "radius_km": {
                "type": "number",
                "exclusiveMinimum": 0,
                "maximum": 20000
              },
              "severity": {
                "$ref": "#/$defs/severity"
              }
            },
            "additionalProperties": false
          }
        }
      },
      "additionalProperties": false
    },
    "image_canvas": {
      "description": "A still image with named regions. Keys are the region ids. The image travels inside the message; an address is never fetched.",
      "type": "object",
      "required": [
        "alt"
      ],
      "properties": {
        "image": {
          "type": "string",
          "maxLength": 2800000,
          "pattern": "^data:image/(png|jpeg|webp);base64,[A-Za-z0-9+/]+={0,2}$"
        },
        "alt": {
          "$ref": "#/$defs/label"
        },
        "caption": {
          "$ref": "#/$defs/line"
        },
        "regions": {
          "type": "array",
          "maxItems": 24,
          "items": {
            "type": "object",
            "required": [
              "id",
              "label",
              "x",
              "y",
              "w",
              "h"
            ],
            "properties": {
              "id": {
                "$ref": "#/$defs/key"
              },
              "label": {
                "$ref": "#/$defs/label"
              },
              "x": {
                "type": "number",
                "minimum": 0,
                "maximum": 1
              },
              "y": {
                "type": "number",
                "minimum": 0,
                "maximum": 1
              },
              "w": {
                "type": "number",
                "exclusiveMinimum": 0,
                "maximum": 1
              },
              "h": {
                "type": "number",
                "exclusiveMinimum": 0,
                "maximum": 1
              },
              "severity": {
                "$ref": "#/$defs/severity"
              }
            },
            "additionalProperties": false
          }
        }
      },
      "additionalProperties": false
    },
    "action_deck": {
      "description": "Choices for the person. Keys are the action ids. A click is reported as USER_ACTION and authorises nothing.",
      "type": "object",
      "required": [
        "actions"
      ],
      "properties": {
        "prompt": {
          "$ref": "#/$defs/line"
        },
        "actions": {
          "type": "array",
          "minItems": 1,
          "maxItems": 6,
          "items": {
            "type": "object",
            "required": [
              "id",
              "label"
            ],
            "properties": {
              "id": {
                "$ref": "#/$defs/id"
              },
              "label": {
                "type": "string",
                "minLength": 1,
                "maxLength": 48,
                "pattern": "^[^\\u0000-\\u001f\\u007f]+$"
              },
              "style": {
                "enum": [
                  "default",
                  "primary",
                  "danger"
                ]
              }
            },
            "additionalProperties": false
          }
        }
      },
      "additionalProperties": false
    },
    "window": {
      "type": "object",
      "required": [
        "id",
        "component",
        "title",
        "payload"
      ],
      "properties": {
        "id": {
          "$ref": "#/$defs/id"
        },
        "component": {
          "enum": [
            "chart_diff",
            "split_diff",
            "entity_card",
            "timeline",
            "map_pin",
            "image_canvas",
            "action_deck"
          ]
        },
        "title": {
          "type": "string",
          "minLength": 1,
          "maxLength": 80,
          "pattern": "^[^\\u0000-\\u001f\\u007f]+$"
        },
        "slot": {
          "enum": [
            "primary_left",
            "secondary_right",
            "bottom_strip",
            "float_anchor"
          ]
        },
        "severity": {
          "$ref": "#/$defs/severity"
        },
        "payload": {
          "type": "object"
        }
      },
      "additionalProperties": false,
      "allOf": [
        {
          "if": {
            "type": "object",
            "properties": {
              "component": {
                "const": "chart_diff"
              }
            },
            "required": [
              "component"
            ]
          },
          "then": {
            "type": "object",
            "properties": {
              "payload": {
                "$ref": "#/$defs/chart_diff"
              }
            }
          }
        },
        {
          "if": {
            "type": "object",
            "properties": {
              "component": {
                "const": "split_diff"
              }
            },
            "required": [
              "component"
            ]
          },
          "then": {
            "type": "object",
            "properties": {
              "payload": {
                "$ref": "#/$defs/split_diff"
              }
            }
          }
        },
        {
          "if": {
            "type": "object",
            "properties": {
              "component": {
                "const": "entity_card"
              }
            },
            "required": [
              "component"
            ]
          },
          "then": {
            "type": "object",
            "properties": {
              "payload": {
                "$ref": "#/$defs/entity_card"
              }
            }
          }
        },
        {
          "if": {
            "type": "object",
            "properties": {
              "component": {
                "const": "timeline"
              }
            },
            "required": [
              "component"
            ]
          },
          "then": {
            "type": "object",
            "properties": {
              "payload": {
                "$ref": "#/$defs/timeline"
              }
            }
          }
        },
        {
          "if": {
            "type": "object",
            "properties": {
              "component": {
                "const": "map_pin"
              }
            },
            "required": [
              "component"
            ]
          },
          "then": {
            "type": "object",
            "properties": {
              "payload": {
                "$ref": "#/$defs/map_pin"
              }
            }
          }
        },
        {
          "if": {
            "type": "object",
            "properties": {
              "component": {
                "const": "image_canvas"
              }
            },
            "required": [
              "component"
            ]
          },
          "then": {
            "type": "object",
            "properties": {
              "payload": {
                "$ref": "#/$defs/image_canvas"
              }
            }
          }
        },
        {
          "if": {
            "type": "object",
            "properties": {
              "component": {
                "const": "action_deck"
              }
            },
            "required": [
              "component"
            ]
          },
          "then": {
            "type": "object",
            "properties": {
              "payload": {
                "$ref": "#/$defs/action_deck"
              }
            }
          }
        }
      ]
    },
    "link": {
      "type": "object",
      "required": [
        "from_window",
        "from_key",
        "to_window",
        "to_key"
      ],
      "properties": {
        "from_window": {
          "$ref": "#/$defs/id"
        },
        "from_key": {
          "$ref": "#/$defs/key"
        },
        "to_window": {
          "$ref": "#/$defs/id"
        },
        "to_key": {
          "$ref": "#/$defs/key"
        },
        "relation": {
          "description": "What ties the two together, as a word: CORRELATED, CAUSAL_SUSPECT, SAME_ENTITY, BEFORE_AFTER, REFERENCES, CONTRADICTS. An unknown word is drawn as CORRELATED.",
          "type": "string",
          "pattern": "^[A-Z][A-Z0-9_]{0,31}$"
        }
      },
      "additionalProperties": false
    },
    "anchor": {
      "type": "object",
      "required": [
        "mode"
      ],
      "properties": {
        "mode": {
          "enum": [
            "cursor_or_reticle",
            "cursor",
            "reticle",
            "screen",
            "edge_dock"
          ]
        },
        "screen_coords": {
          "type": "array",
          "prefixItems": [
            {
              "type": "number"
            },
            {
              "type": "number"
            }
          ],
          "items": false,
          "minItems": 2,
          "maxItems": 2
        }
      },
      "additionalProperties": false
    },
    "briefing": {
      "description": "The storyline told in order. Each beat is one sentence; it may name the window it is about and a key in it. Without beats the HUD writes them from the scene, so {\"voice\":\"off\"} alone asks for a captioned telling with no speech.",
      "type": "object",
      "properties": {
        "headline": {
          "$ref": "#/$defs/line"
        },
        "voice": {
          "enum": [
            "auto",
            "off"
          ]
        },
        "beats": {
          "type": "array",
          "minItems": 0,
          "maxItems": 24,
          "items": {
            "type": "object",
            "required": [
              "id",
              "say"
            ],
            "properties": {
              "id": {
                "$ref": "#/$defs/id"
              },
              "say": {
                "type": "string",
                "minLength": 1,
                "maxLength": 400,
                "pattern": "^[^\\u0000-\\u001f\\u007f]+$"
              },
              "window": {
                "$ref": "#/$defs/id"
              },
              "focus_key": {
                "$ref": "#/$defs/key"
              },
              "hold_ms": {
                "type": "integer",
                "minimum": 800,
                "maximum": 20000
              }
            },
            "additionalProperties": false
          }
        },
        "sources": {
          "type": "array",
          "maxItems": 8,
          "items": {
            "type": "object",
            "required": [
              "label"
            ],
            "properties": {
              "label": {
                "$ref": "#/$defs/label"
              },
              "at": {
                "type": "string",
                "format": "date-time"
              }
            },
            "additionalProperties": false
          }
        }
      },
      "additionalProperties": false
    },
    "scene_spawn": {
      "type": "object",
      "required": [
        "type",
        "storyline_id"
      ],
      "properties": {
        "type": {
          "const": "SCENE_SPAWN"
        },
        "storyline_id": {
          "$ref": "#/$defs/id"
        },
        "phase": {
          "enum": [
            "TRIAGE",
            "CHAIN",
            "COMPARE"
          ]
        },
        "ttl_seconds": {
          "anyOf": [
            {
              "type": "integer",
              "minimum": 5,
              "maximum": 86400
            },
            {
              "type": "null"
            }
          ]
        },
        "title": {
          "$ref": "#/$defs/line"
        },
        "hypothesis": {
          "type": "string",
          "maxLength": 240,
          "pattern": "^[^\\u0000-\\u001f\\u007f]*$"
        },
        "anchor": {
          "$ref": "#/$defs/anchor"
        },
        "windows": {
          "type": "array",
          "maxItems": 12,
          "items": {
            "$ref": "#/$defs/window"
          }
        },
        "links": {
          "type": "array",
          "maxItems": 64,
          "items": {
            "$ref": "#/$defs/link"
          }
        },
        "briefing": {
          "$ref": "#/$defs/briefing"
        },
        "provider": {
          "description": "Which app opened the storyline. The bus writes it; a provider's own value is replaced.",
          "type": "string",
          "pattern": "^[a-z][a-z0-9-]{1,63}$"
        }
      },
      "additionalProperties": false
    },
    "sync_focus": {
      "type": "object",
      "required": [
        "type",
        "storyline_id",
        "source_window",
        "focus_key"
      ],
      "properties": {
        "type": {
          "const": "SYNC_FOCUS"
        },
        "storyline_id": {
          "$ref": "#/$defs/id"
        },
        "source_window": {
          "$ref": "#/$defs/id"
        },
        "focus_key": {
          "$ref": "#/$defs/key"
        },
        "active": {
          "type": "boolean"
        },
        "lock": {
          "type": "boolean"
        }
      },
      "additionalProperties": false
    },
    "scene_resolve": {
      "type": "object",
      "required": [
        "type",
        "storyline_id"
      ],
      "properties": {
        "type": {
          "const": "SCENE_RESOLVE"
        },
        "storyline_id": {
          "$ref": "#/$defs/id"
        },
        "summary_badge": {
          "$ref": "#/$defs/line"
        },
        "collapse_mode": {
          "enum": [
            "retract_to_pill",
            "dismiss"
          ]
        },
        "resolved_by": {
          "enum": [
            "agent",
            "user",
            "ttl"
          ]
        }
      },
      "additionalProperties": false
    },
    "user_action": {
      "type": "object",
      "required": [
        "type",
        "storyline_id",
        "source_window",
        "action_id"
      ],
      "properties": {
        "type": {
          "const": "USER_ACTION"
        },
        "storyline_id": {
          "$ref": "#/$defs/id"
        },
        "source_window": {
          "$ref": "#/$defs/id"
        },
        "action_id": {
          "$ref": "#/$defs/id"
        }
      },
      "additionalProperties": false
    },
    "window_closed": {
      "type": "object",
      "required": [
        "type",
        "storyline_id",
        "window_id"
      ],
      "properties": {
        "type": {
          "const": "WINDOW_CLOSED"
        },
        "storyline_id": {
          "$ref": "#/$defs/id"
        },
        "window_id": {
          "$ref": "#/$defs/id"
        },
        "reason": {
          "enum": [
            "user",
            "ttl",
            "resolved"
          ]
        }
      },
      "additionalProperties": false
    }
  }
};
