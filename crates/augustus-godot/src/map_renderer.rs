// SPDX-License-Identifier: GPL-3.0-only

//! 地图资源桥接。地图状态由 AugustusSession 持有，渲染器只缓存 Godot 资源句柄。

use godot::{classes::ImageTexture, prelude::*};

use crate::session::AugustusSession;

#[derive(GodotClass)]
#[class(init, base = RefCounted)]
pub struct AugustusMapRenderer {
    session: Option<Gd<AugustusSession>>,
    map_texture: Option<Gd<ImageTexture>>,
    political_texture: Option<Gd<ImageTexture>>,
    owner_texture: Option<Gd<ImageTexture>>,
    terrain_color: Option<Gd<ImageTexture>>,
    terrain_atlas: Option<Gd<ImageTexture>>,
    terrain_index: Option<Gd<ImageTexture>>,
    water_color: Option<Gd<ImageTexture>>,
    water_detail: Option<Gd<ImageTexture>>,
    country_border: Option<Gd<ImageTexture>>,
    province_border: Option<Gd<ImageTexture>>,
}

#[godot_api]
impl AugustusMapRenderer {
    #[func]
    fn bind_session(&mut self, session: Gd<AugustusSession>) {
        let textures = session.bind().texture_snapshot();
        self.session = Some(session);
        self.map_texture = textures[0].clone();
        self.political_texture = textures[1].clone();
        self.owner_texture = textures[2].clone();
        self.terrain_color = textures[3].clone();
        self.terrain_atlas = textures[4].clone();
        self.terrain_index = textures[5].clone();
        self.water_color = textures[6].clone();
        self.water_detail = textures[7].clone();
        self.country_border = textures[8].clone();
        self.province_border = self
            .session
            .as_ref()
            .and_then(|session| session.bind().province_border_texture());
    }

    #[func]
    fn refresh_dirty_provinces(&mut self, _ids: PackedInt64Array) {
        // M0 保持完整纹理刷新管线。M3 再接入局部脏矩形上传。
    }

    #[func]
    fn get_map_texture(&self) -> Option<Gd<ImageTexture>> {
        self.map_texture.clone()
    }

    #[func]
    fn get_political_texture(&self) -> Option<Gd<ImageTexture>> {
        self.political_texture.clone()
    }

    #[func]
    fn get_owner_texture(&self) -> Option<Gd<ImageTexture>> {
        self.owner_texture.clone()
    }

    #[func]
    fn get_terrain_color_texture(&self) -> Option<Gd<ImageTexture>> {
        self.terrain_color.clone()
    }

    #[func]
    fn get_terrain_atlas_texture(&self) -> Option<Gd<ImageTexture>> {
        self.terrain_atlas.clone()
    }

    #[func]
    fn get_terrain_index_texture(&self) -> Option<Gd<ImageTexture>> {
        self.terrain_index.clone()
    }

    #[func]
    fn get_water_color_texture(&self) -> Option<Gd<ImageTexture>> {
        self.water_color.clone()
    }

    #[func]
    fn get_water_detail_texture(&self) -> Option<Gd<ImageTexture>> {
        self.water_detail.clone()
    }

    #[func]
    fn get_country_border_texture(&self) -> Option<Gd<ImageTexture>> {
        self.country_border.clone()
    }

    #[func]
    fn get_province_border_texture(&self) -> Option<Gd<ImageTexture>> {
        self.province_border.clone()
    }

    /// 返回共享地图着色器所用的增强地表纹理；原版资源不齐时返回空字典。
    #[func]
    fn get_surface_details(&self) -> VarDictionary {
        self.session.as_ref().map_or_else(VarDictionary::new, |session| session.bind().surface_details())
    }
}
