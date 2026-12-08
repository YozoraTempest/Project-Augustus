# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

## 仅登记地图摆位与资源路径；网格和贴图等对应分块第一次可见时再上传。
static func index(root: String, catalog: Dictionary, dimensions: Vector2, urban: Dictionary) -> Dictionary:
	var entities := {"pyramids":{"file":"gfx/models/Buildings/Muslim/pyramids.mesh","scale":1.}}
	var entity_re := RegEx.create_from_string(r'entity\s*=\s*\{\s*name\s*=\s*"([^"]+)"\s*pdxmesh\s*=\s*"([^"]+)"')
	var mesh_re := RegEx.create_from_string(r'pdxmesh\s*=\s*\{\s*name\s*=\s*"([^"]+)"\s*file\s*=\s*"([^"]+)"\s*scale\s*=\s*([\d.]+)')
	for pack_id: String in ["dlc007_national_monuments","dlc009_national_monuments_ii"]:
		var path := "dlc/%s/%s.zip" % [pack_id,pack_id.get_slice("_",0)]
		var pack := ZIPReader.new()
		if not FileAccess.file_exists(root.path_join(path)) or pack.open(root.path_join(path)) != OK:
			continue
		var mesh_defs := {}
		var suffix := "nammi" if pack_id.begins_with("dlc007") else "nammi2"
		var defs := pack.read_file("interface/assets/%s_ambient_objects.gfx" % suffix).get_string_from_ascii()
		for m: RegExMatch in mesh_re.search_all(defs):
			mesh_defs[m.get_string(1)] = {"file":m.get_string(2),"scale":m.get_string(3).to_float(),"pack":pack,"archive":root.path_join(path)}
		var names := pack.read_file("gfx/entities/ambient_object_%s.asset" % suffix).get_string_from_ascii()
		for m: RegExMatch in entity_re.search_all(names):
			if mesh_defs.has(m.get_string(2)):
				entities[m.get_string(1)] = mesh_defs[m.get_string(2)]
	var source := GameSession.assets.read_content_text(root,"map/ambient_object.txt")
	var homes := {}
	var projects := GameSession.assets.read_content_text(root,"common/great_projects/01_monuments.txt")
	var projects_re := RegEx.create_from_string(r'(?m)^([\w]+)\s*=\s*\{(?:\s|#[^\n]*)*start\s*=\s*(\d+)')
	var definitions := projects_re.search_all(projects)
	var on_map := RegEx.create_from_string(r'(?m)^\s*show_ambient_object\s*=\s*([\w]+)')
	for i in definitions.size():
		var m := definitions[i]
		var stop: int = definitions[i+1].get_start() if i+1<definitions.size() else projects.length()
		var province := m.get_string(2).to_int()
		homes[m.get_string(1)] = province
		for target: RegExMatch in on_map.search_all(projects,m.get_end(),stop):
			homes[target.get_string(1)] = province
	var header := RegEx.create_from_string(r'(?m)^\s*type\s*=\s*"([^"]+)"')
	var scale_re := RegEx.create_from_string(r'\bscale\s*=\s*([\d.]+)')
	var site_re := RegEx.create_from_string(r'name\s*=\s*"([^"]+)"\s*hidden_on_start\s*=\s*no\s*position\s*=\s*\{\s*([-\d.]+)\s+([-\d.]+)\s+([-\d.]+)\s*\}\s*rotation\s*=\s*\{\s*[-\d.]+\s+([-\d.]+)')
	var headers := header.search_all(source)
	var tiles := {}
	for i in headers.size():
		var name: String = headers[i].get_string(1)
		if not entities.has(name): continue
		var end: int = headers[i+1].get_start() if i+1<headers.size() else source.length()
		var body := source.substr(headers[i].get_end(),end-headers[i].get_end())
		var scale_hit := scale_re.search(body)
		catalog[name] = entities[name]
		for hit: RegExMatch in site_re.search_all(body):
			var x := fposmod(hit.get_string(2).to_float(),dimensions.x)
			var z := dimensions.y-hit.get_string(4).to_float()
			var key := Vector2i(Vector2(x,z)/128.)
			if not tiles.has(key): tiles[key] = []
			var kind := name.trim_prefix("nammi2_").trim_prefix("nammi_").trim_suffix("_entity")
			var id: int = homes.get(hit.get_string(1),homes.get("pyramid_of_cheops" if kind=="pyramids" else kind,0))
			if id == 0: id = GameSession.session.province_at(Vector2i(x,z))
			var host := 0 if kind in ["mount_fuji","old_faithful_geyser"] else id
			var row := {"model":name,"host":host,"site":Vector4(x,z,hit.get_string(3).to_float(),-deg_to_rad(hit.get_string(5).to_float())),
				"landmark_scale":float(entities[name].scale)*scale_hit.get_string(1).to_float()}
			tiles[key].append(row)
			if host > 0:
				if not urban.has(host): urban[host] = []
				urban[host].append(row)
	return tiles
