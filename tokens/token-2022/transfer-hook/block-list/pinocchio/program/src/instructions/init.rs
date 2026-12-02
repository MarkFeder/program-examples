use pinocchio::{
    cpi::Signer,
    instruction::seeds,
    sysvars::{rent::Rent, Sysvar},
    AccountView, Address, ProgramResult,
};

use crate::{load_mut_unchecked, BlockListError, Config, Discriminator, Transmutable};

/// The upgradeable BPF loader, which owns every program's ProgramData account.
const BPF_LOADER_UPGRADEABLE_ID: Address = Address::from_str_const("BPFLoaderUpgradeab1e11111111111111111111111");

/// Returns whether `program_data` is this program's ProgramData account and
/// names `authority` as its upgrade authority.
///
/// ProgramData (`UpgradeableLoaderState::ProgramData`) starts with a u32 tag
/// (3) and the u64 deploy slot, then the upgrade authority as an
/// `Option<Pubkey>`: a 1-byte tag at offset 12 and the key at 13..45.
fn is_upgrade_authority(program_data: &AccountView, authority: &AccountView) -> bool {
    let (expected, _) = Address::find_program_address(&[crate::ID.as_ref()], &BPF_LOADER_UPGRADEABLE_ID);
    if program_data.address() != &expected || !program_data.owned_by(&BPF_LOADER_UPGRADEABLE_ID) {
        return false;
    }
    let Ok(data) = program_data.try_borrow() else {
        return false;
    };
    data.len() >= 45
        && data[0..4] == 3u32.to_le_bytes()
        && data[12] == 1
        && &data[13..45] == authority.address().as_ref()
}

pub struct Init<'a> {
    pub authority: &'a AccountView,
    pub config: &'a AccountView,
    pub system_program: &'a AccountView,
    pub config_bump: u8,
}

impl<'a> Discriminator for Init<'a> {
    const DISCRIMINATOR: u8 = 0xF1;
}

impl<'a> TryFrom<&'a [AccountView]> for Init<'a> {
    type Error = BlockListError;

    fn try_from(accounts: &'a [AccountView]) -> Result<Self, Self::Error> {
        let [authority, config, program_data, system_program] = accounts else {
            return Err(BlockListError::NotEnoughAccounts);
        };

        if !authority.is_signer() {
            return Err(BlockListError::InvalidAuthority);
        }

        // Only the program's upgrade authority (by default whoever deployed it)
        // may create the config. Otherwise anyone could claim the block list
        // between deploying the program and initializing it.
        if !is_upgrade_authority(program_data, authority) {
            return Err(BlockListError::NotUpgradeAuthority);
        }

        /* do we really need to check this? its going to fail silently if not writable
        if !config.is_writable {
            return Err(BlockListError::InvalidInstruction);
        }*/

        // derive config account
        let (_, config_bump) = Address::find_program_address(&[Config::SEED_PREFIX], &crate::ID);
        // no need to check if address is valid
        // cpi call with config as signer, runtime will check if the right account has been signer escalated

        //if config_account.ne(config.address()) {
        //    return Err(BlockListError::InvalidConfigAccount);
        //}

        // check if system program is valid
        if system_program.address().ne(&pinocchio_system::ID) {
            return Err(BlockListError::InvalidSystemProgram);
        }

        Ok(Self { authority, config, system_program, config_bump })
    }
}

impl<'a> Init<'a> {
    pub fn process(&self) -> ProgramResult {
        let lamports = Rent::get()?.try_minimum_balance(Config::LEN)?;

        let bump_seed = [self.config_bump];
        let seeds = seeds!(Config::SEED_PREFIX, &bump_seed);
        let signer = Signer::from(&seeds);

        pinocchio_system::instructions::CreateAccount {
            from: self.authority,
            to: self.config,
            lamports,
            space: Config::LEN as u64,
            owner: &crate::ID,
        }
        .invoke_signed(&[signer])?;

        let mut config_account = *self.config;
        let mut data = config_account.try_borrow_mut()?;
        let config = unsafe { load_mut_unchecked::<Config>(&mut data)? };
        config.discriminator = Config::DISCRIMINATOR;
        config.authority = *self.authority.address();

        Ok(())
    }
}
