# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

## 按文件顺序返回 PDX 二进制节点。只复制调用方需要的字段，浮点和整数保持原始字节。
static func read(bytes: PackedByteArray, keys: Array) -> Array[Dictionary]:
	var rows: Array[Dictionary] = []
	var header := bytes.slice(0,4).get_string_from_ascii()
	if header == "@@t@":
		return _text_sections(bytes.get_string_from_ascii(),keys)
	if header != "@@b@":
		return rows
	var at := 4
	var fields := {}
	while at < bytes.size():
		if bytes[at] == 91:
			var end := bytes.find(0,at)
			if end < 0: break
			var first := at
			while first < end and bytes[first] == 91: first += 1
			fields = {}
			rows.append({"level":first-at,"name":bytes.slice(first,end).get_string_from_ascii(),"fields":fields})
			at = end+1
		elif bytes[at] == 33 and at+2 < bytes.size():
			var n := int(bytes[at+1])
			if at+7+n > bytes.size(): break
			var key := bytes.slice(at+2,at+n+2).get_string_from_ascii()
			var kind := int(bytes[at+2+n])
			var count := int(bytes.decode_u32(at+3+n))
			at += 7+n
			if kind == 115:
				for _k in count:
					if at+4 > bytes.size(): return rows
					var length := int(bytes.decode_u32(at))
					at += 4
					if at+length > bytes.size(): return rows
					if key in keys:
						fields["normal_map" if key=="n" else key] = bytes.slice(at,at+length-int(length>0 and bytes[at+length-1]==0)).get_string_from_ascii()
					at += length
			else:
				var end := at+4*count
				if end > bytes.size(): return rows
				if key in keys:
					fields[key] = bytes.slice(at,end)
				at = end
		else:
			break
	return rows


## 原版也用文本 PDX 存储部分美洲建筑；把同名字段交给和二进制模型相同的网格解码器。
static func _text_sections(source: String, keys: Array) -> Array[Dictionary]:
	var rows: Array[Dictionary] = []
	var fields := {}
	for raw: String in source.split("\n",false):
		var line := raw.strip_edges()
		if line.begins_with("["):
			var name := line.lstrip("[")
			fields = {}
			rows.append({"level":line.length()-name.length(),"name":name.rstrip("]"),"fields":fields})
			continue
		var part := line.split(" ",false,3)
		if part.size()!=4 or part[0] not in keys: continue
		if part[1]=="s":
			fields["normal_map" if part[0]=="n" else part[0]] = part[3].trim_prefix('"').trim_suffix('"')
		elif part[1]=="f" or part[1]=="i":
			var values := part[3].split_floats(" ",false)
			if values.size()!=part[2].to_int(): continue
			fields[part[0]] = PackedFloat32Array(Array(values)).to_byte_array() if part[1]=="f" else PackedInt32Array(Array(values)).to_byte_array()
	return rows

