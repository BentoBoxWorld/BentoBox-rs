/// Rank values, the same numbers Java BentoBox uses so that data can migrate.
pub struct RanksManager;

impl RanksManager {
    pub const ADMIN_RANK: i32 = 10000;
    pub const MOD_RANK: i32 = 5000;
    pub const OWNER_RANK: i32 = 1000;
    pub const SUB_OWNER_RANK: i32 = 900;
    pub const MEMBER_RANK: i32 = 500;
    pub const TRUSTED_RANK: i32 = 400;
    pub const COOP_RANK: i32 = 200;
    pub const VISITOR_RANK: i32 = 0;
    pub const BANNED_RANK: i32 = -1;

    /// The rank's name as used in locale keys, e.g. `owner`.
    pub fn name(rank: i32) -> &'static str {
        match rank {
            r if r >= Self::ADMIN_RANK => "admin",
            r if r >= Self::MOD_RANK => "mod",
            r if r >= Self::OWNER_RANK => "owner",
            r if r >= Self::SUB_OWNER_RANK => "sub-owner",
            r if r >= Self::MEMBER_RANK => "member",
            r if r >= Self::TRUSTED_RANK => "trusted",
            r if r >= Self::COOP_RANK => "coop",
            r if r >= Self::VISITOR_RANK => "visitor",
            _ => "banned",
        }
    }
}
