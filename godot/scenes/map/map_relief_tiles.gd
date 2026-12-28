# SPDX-License-Identifier: GPL-3.0-only
extends RefCounted

const TILE_CELLS := 64


## 保留整幅地图的顶点位置、UV 和三角形，只把网格分成可被各相机独立剔除的块。
static func from_plane(plane: PlaneMesh) -> Array[ArrayMesh]:
	var cells := Vector2i(plane.subdivide_width + 1, plane.subdivide_depth + 1)
	var tiles := Vector2i(ceili(float(cells.x) / TILE_CELLS), ceili(float(cells.y) / TILE_CELLS))
	var surface := plane.surface_get_arrays(0)
	var prepared: Array[Array] = []
	prepared.resize(tiles.x * tiles.y)
	var group := WorkerThreadPool.add_group_task(
		_prepare.bind(prepared, tiles, cells, surface), prepared.size(), -1, true)
	WorkerThreadPool.wait_for_group_task_completion(group)
	var result: Array[ArrayMesh] = []
	for arrays: Array in prepared:
		var mesh := ArrayMesh.new()
		mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
		result.append(mesh)
	return result


static func _prepare(index: int, prepared: Array[Array], tiles: Vector2i, cells: Vector2i, surface: Array) -> void:
	var start := Vector2i(index % tiles.x, index / tiles.x) * TILE_CELLS
	var count := (cells - start).min(Vector2i.ONE * TILE_CELLS)
	var stride := cells.x + 1
	var vertices: PackedVector3Array = surface[Mesh.ARRAY_VERTEX]
	var normals: PackedVector3Array = surface[Mesh.ARRAY_NORMAL]
	var tangents: PackedFloat32Array = surface[Mesh.ARRAY_TANGENT]
	var uvs: PackedVector2Array = surface[Mesh.ARRAY_TEX_UV]
	var tile_vertices := PackedVector3Array()
	var tile_normals := PackedVector3Array()
	var tile_tangents := PackedFloat32Array()
	var tile_uvs := PackedVector2Array()
	for row in count.y + 1:
		var first := (start.y + row) * stride + start.x
		var end := first + count.x + 1
		tile_vertices.append_array(vertices.slice(first, end))
		tile_normals.append_array(normals.slice(first, end))
		tile_tangents.append_array(tangents.slice(first * 4, end * 4))
		tile_uvs.append_array(uvs.slice(first, end))
	var indices := PackedInt32Array()
	indices.resize(count.x * count.y * 6)
	var cursor := 0
	for y in count.y:
		for x in count.x:
			var a := y * (count.x + 1) + x
			var b := a + count.x + 1
			indices[cursor] = a
			indices[cursor + 1] = a + 1
			indices[cursor + 2] = b
			indices[cursor + 3] = a + 1
			indices[cursor + 4] = b + 1
			indices[cursor + 5] = b
			cursor += 6
	var tile: Array = []
	tile.resize(Mesh.ARRAY_MAX)
	tile[Mesh.ARRAY_VERTEX] = tile_vertices
	tile[Mesh.ARRAY_NORMAL] = tile_normals
	tile[Mesh.ARRAY_TANGENT] = tile_tangents
	tile[Mesh.ARRAY_TEX_UV] = tile_uvs
	tile[Mesh.ARRAY_INDEX] = indices
	prepared[index] = tile


## 主地图和投影共用原始三角面，各相机按自己的范围剔除屏幕外的块。
static func attach(parent: MeshInstance3D, tiles: Array[ArrayMesh], material: Material, layer := 1) -> void:
	for mesh: ArrayMesh in tiles:
		var tile := MeshInstance3D.new()
		tile.mesh = mesh
		tile.material_override = material
		tile.layers = layer
		tile.extra_cull_margin = parent.extra_cull_margin
		tile.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		parent.add_child(tile)
