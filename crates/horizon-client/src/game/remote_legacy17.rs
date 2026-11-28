//! Native 1.7 presentation, applied to the live game after the transport has
//! validated its historical wire layout. No protocol-47 wire decoder is used.
use super::Game;
use horizon_client::{Result, containers::BlockEntity, mobs::leash::Holder};
use horizon_protocol::{
    legacy17::presentation::{self, Packet},
    packets::play::{self, Clientbound as C},
};

impl Game<'_> {
    pub(super) fn handle_legacy17_presentation(&mut self, packet: Packet) -> Result<()> {
        match packet {
            Packet::Collect { item, collector } => {
                self.handle_packet(C::TakeItemEntity(play::TakeItemEntity {
                    item,
                    player: collector,
                    amount: 1,
                }))?;
            }
            Packet::Attach {
                entity,
                vehicle,
                leash: false,
            } => {
                let Some(r) = self.remote.as_mut() else {
                    return Ok(());
                };
                let updates = r.legacy17_mounts.attach(entity, vehicle)?;
                for (vehicle, passengers) in updates {
                    self.remote_set_passengers(vehicle, &passengers);
                }
            }
            Packet::Attach {
                entity,
                vehicle,
                leash: true,
            } => {
                // -1 detaches in 1.7. Entity zero is a valid holder, unlike the
                // modern packet's zero sentinel, so do not pass it through.
                let holder = if vehicle == -1 {
                    None
                } else if self.remote.as_ref().is_some_and(|r| r.entity_id == vehicle) {
                    Some(Holder::Player)
                } else if let Some(&pos) = self.remote_knots.get(&(vehicle as u32)) {
                    Some(Holder::Knot(pos))
                } else if self.boats.iter().any(|b| b.id == vehicle as u32) {
                    Some(Holder::Boat(vehicle as u32))
                } else {
                    Some(Holder::Mob(vehicle as u32))
                };
                if let Some(m) = self.mobs.iter_mut().find(|m| m.id == entity as u32) {
                    m.extra.leash = holder;
                }
            }
            Packet::Sound {
                name,
                position: [x, y, z],
                volume,
                pitch,
            } => {
                let name = presentation::sound_name(&name)
                    .map(str::to_owned)
                    .unwrap_or_else(|| {
                        if name.contains(':') {
                            name
                        } else {
                            format!("minecraft:{name}")
                        }
                    });
                self.handle_packet(C::Sound(play::Sound {
                    sound: (0, Some((name, None))),
                    source: 0,
                    x,
                    y,
                    z,
                    volume,
                    pitch,
                    seed: 0,
                }))?;
            }
            Packet::Sign { position, lines } => {
                if let Some(BlockEntity::Sign(sign)) = self.legacy17_sign(position) {
                    sign.front.lines = lines;
                    // Plain historical text never supplies click commands.
                    sign.front.click = Default::default();
                }
            }
            Packet::OpenSign { position } => {
                if self.legacy17_sign(position).is_some() {
                    self.remote_open_sign_editor(play::OpenSignEditor {
                        pos: position,
                        front: true,
                    });
                }
            }
            Packet::Map { id, update } => self.legacy17_map(id, update)?,
            Packet::Plugin { .. } => {} // Brand is handled by the network thread.
        }
        Ok(())
    }

    fn legacy17_sign(&mut self, pos: [i32; 3]) -> Option<&mut BlockEntity> {
        let state = self.world.block(pos[0], pos[1], pos[2]);
        let name = &self.pack.assets.registry.state(state)?.name;
        if !matches!(
            name.as_ref(),
            "minecraft:oak_sign" | "minecraft:oak_wall_sign"
        ) {
            return None;
        }
        let new = BlockEntity::for_block(name)?;
        let key = (pos[0], pos[1], pos[2]);
        if !matches!(
            self.world.block_entities.get(&key),
            Some(BlockEntity::Sign(_))
        ) {
            self.world.block_entities.insert(key, new);
        }
        self.world.block_entities.get_mut(&key)
    }
}
