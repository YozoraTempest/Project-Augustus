# SPDX-License-Identifier: GPL-3.0-only
extends Node

var _colour_codes := RegEx.create_from_string("§.")

## Resolve a plain UI label from the mounted EU4 catalog. Before an installation
## is mounted, launcher controls use the bundled English translation instead.
func label(key: String) -> String:
	if GameSession.assets != null:
		var value := GameSession.assets.localisation_source(key)
		if not value.is_empty():
			return _colour_codes.sub(value, "", true) if "§" in value else value
	return tr(key)
