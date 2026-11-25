//! Refuse a pad link that is not paired and encrypted.
//!
//! The pad firmware only accepts writes and only notifies over an encrypted, bonded link
//! (Just Works, LE Secure Connections). A look-alike that copies the pad's address but has no
//! bond key cannot encrypt, so proving the *current* link is encrypted proves it is our pad.
//! `IsPaired` alone is not enough: it says Windows holds a key, not that this link used it.
//!
//! [`link_check`] is the pure decision; the WinRT calls sit in [`win`] so the rule is testable.

/// What to do with a freshly connected link.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum LinkCheck {
    Accept,
    Pair,
    Reject(&'static str),
}

pub(crate) const NOT_ENCRYPTED: &str = "The OASIS interface did not set up an encrypted link, so OASIS ignored it. Its pairing with this PC is out of date (the interface was reset or reflashed): choose Pair again.";
// The pad keeps its bond and refuses a PC that lost its own (removed in Windows settings) until
// pairing mode is opened on the pad.
pub(crate) const NOT_PAIRED: &str = "The OASIS interface refused to pair. Hold Button 1 + 3 on the interface for 4 seconds to let it pair with this PC, then try again.";

/// `paired`: Windows holds a bond for this address. `encrypted`: this link is encrypted (only
/// probed when paired). `pairing_tried`: we already asked Windows to pair on this connect.
pub(crate) fn link_check(paired: bool, encrypted: bool, pairing_tried: bool) -> LinkCheck {
    match (paired, encrypted) {
        (true, true) => LinkCheck::Accept,
        // Never re-pair over an existing bond: that would let a look-alike replace the real pad's key.
        (true, false) => LinkCheck::Reject(NOT_ENCRYPTED),
        (false, _) if !pairing_tried => LinkCheck::Pair,
        (false, _) => LinkCheck::Reject(NOT_PAIRED),
    }
}

#[cfg(windows)]
pub(crate) mod win {
    use oasis_platform::ports::PlatformError;
    use uuid::Uuid;
    use windows::core::{Ref, GUID};
    use windows::Devices::Bluetooth::GenericAttributeProfile::{
        GattClientCharacteristicConfigurationDescriptorValue, GattCommunicationStatus, GattDeviceService,
        GattProtectionLevel,
    };
    use windows::Devices::Bluetooth::{BluetoothCacheMode, BluetoothLEDevice};
    use windows::Devices::Enumeration::{
        DeviceInformationCustomPairing, DevicePairingKinds, DevicePairingProtectionLevel,
        DevicePairingRequestedEventArgs,
    };
    use windows::Foundation::TypedEventHandler;

    use std::sync::mpsc;
    use std::time::Duration;

    use super::{link_check, LinkCheck};

    /// The longest OASIS waits for the pad to finish pairing (Just Works takes a second or two).
    const PAIR_TIMEOUT: Duration = Duration::from_secs(15);

    /// Fail closed: any WinRT error refuses the link; the connector retries on the next advertisement.
    fn check_failed(e: windows::core::Error) -> PlatformError {
        PlatformError::Unavailable(format!(
            "OASIS could not check that the interface link is encrypted ({}). It will retry.",
            e.message()
        ))
    }

    /// Ok when the connected pad at `address` is paired and this link is encrypted, pairing
    /// (Just Works) first if Windows has no bond yet. Blocks; call outside the tokio runtime.
    pub(crate) fn verify(address: u64, service: Uuid, tx: Uuid) -> Result<(), PlatformError> {
        let device = BluetoothLEDevice::FromBluetoothAddressAsync(address)
            .and_then(|op| op.join())
            .map_err(check_failed)?;
        let mut pairing_tried = false;
        loop {
            let paired = is_paired(&device).map_err(check_failed)?;
            let encrypted = paired && link_encrypted(&device, service, tx).map_err(check_failed)?;
            match link_check(paired, encrypted, pairing_tried) {
                LinkCheck::Accept => return Ok(()),
                LinkCheck::Reject(why) => return Err(PlatformError::NotPaired(why.into())),
                LinkCheck::Pair => {
                    pairing_tried = true;
                    pair(&device).map_err(check_failed)?;
                }
            }
        }
    }

    /// Local lookup in Windows' bond store, no radio traffic.
    fn is_paired(device: &BluetoothLEDevice) -> windows::core::Result<bool> {
        device.DeviceInformation()?.Pairing()?.IsPaired()
    }

    /// Just Works pairing with at least encryption, accepted by OASIS itself (custom pairing: no
    /// Windows dialog). Gives up after `PAIR_TIMEOUT`. The outcome is re-read by `is_paired`.
    fn pair(device: &BluetoothLEDevice) -> windows::core::Result<()> {
        let custom: DeviceInformationCustomPairing = device.DeviceInformation()?.Pairing()?.Custom()?;
        let token = custom.PairingRequested(&TypedEventHandler::new(
            |_: Ref<DeviceInformationCustomPairing>, args: Ref<DevicePairingRequestedEventArgs>| {
                let args = args.ok()?;
                if args.PairingKind()? == DevicePairingKinds::ConfirmOnly {
                    args.Accept()?;
                }
                Ok(())
            },
        ))?;
        let result = custom
            .PairWithProtectionLevelAsync(DevicePairingKinds::ConfirmOnly, DevicePairingProtectionLevel::Encryption)
            .and_then(|op| {
                let (done, finished) = mpsc::channel();
                op.when(move |result| {
                    let _ = done.send(result.map(|_| ()));
                })?;
                // Only on the pairing path, never on a bonded reconnect.
                finished.recv_timeout(PAIR_TIMEOUT).unwrap_or_else(|_| op.Cancel())
            });
        let _ = custom.RemovePairingRequested(token);
        result
    }

    /// Drop Windows' bond with the pad at `address` (a stale one: the pad was reset). Local, quick.
    pub(crate) fn unpair(address: u64) -> windows::core::Result<()> {
        let device = BluetoothLEDevice::FromBluetoothAddressAsync(address)?.join()?;
        let pairing = device.DeviceInformation()?.Pairing()?;
        if pairing.IsPaired()? {
            pairing.UnpairAsync()?.join()?;
        }
        Ok(())
    }

    /// One GATT write with `EncryptionRequired`: Windows must encrypt the link (with the bond
    /// key) before sending it, so success proves the link is encrypted. It enables notify on TX,
    /// which btleplug's subscribe repeats right after, so the write changes nothing on the pad.
    /// Must run before btleplug opens the service (see `BleTransport::connect`).
    fn link_encrypted(device: &BluetoothLEDevice, service: Uuid, tx: Uuid) -> windows::core::Result<bool> {
        let services = device
            .GetGattServicesForUuidWithCacheModeAsync(GUID::from_u128(service.as_u128()), BluetoothCacheMode::Cached)?
            .join()?;
        if services.Status()? != GattCommunicationStatus::Success || services.Services()?.Size()? == 0 {
            return Ok(false);
        }
        let svc = services.Services()?.GetAt(0)?;
        let proven = cccd_write_encrypted(&svc, tx);
        // Release our handle at once: while it is open Windows refuses btleplug's (sharing violation).
        let _ = svc.Close();
        proven
    }

    fn cccd_write_encrypted(svc: &GattDeviceService, tx: Uuid) -> windows::core::Result<bool> {
        let find = |mode| svc.GetCharacteristicsForUuidWithCacheModeAsync(GUID::from_u128(tx.as_u128()), mode)?.join();
        let found = |r: &windows::Devices::Bluetooth::GenericAttributeProfile::GattCharacteristicsResult| {
            Ok::<_, windows::core::Error>(r.Status()? == GattCommunicationStatus::Success && r.Characteristics()?.Size()? > 0)
        };
        // The proof now runs before btleplug's discovery, so a pad paired a moment ago may have
        // nothing cached yet: ask the pad then (bonded reconnects stay on the fast cached path).
        let mut chars = find(BluetoothCacheMode::Cached)?;
        if !found(&chars)? {
            chars = find(BluetoothCacheMode::Uncached)?;
            if !found(&chars)? {
                return Ok(false);
            }
        }
        let tx = chars.Characteristics()?.GetAt(0)?;
        tx.SetProtectionLevel(GattProtectionLevel::EncryptionRequired)?;
        let status = tx
            .WriteClientCharacteristicConfigurationDescriptorAsync(GattClientCharacteristicConfigurationDescriptorValue::Notify)?
            .join()?;
        Ok(status == GattCommunicationStatus::Success)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_paired_encrypted_link_is_accepted() {
        assert_eq!(link_check(true, true, false), LinkCheck::Accept);
        assert_eq!(link_check(true, true, true), LinkCheck::Accept);
    }

    #[test]
    fn an_unpaired_pad_is_paired_once_then_refused() {
        assert_eq!(link_check(false, false, false), LinkCheck::Pair);
        assert_eq!(link_check(false, false, true), LinkCheck::Reject(NOT_PAIRED));
    }

    #[test]
    fn a_bonded_address_that_cannot_encrypt_is_refused_without_re_pairing() {
        // A look-alike using the real pad's address: Windows has a bond, the link has no encryption.
        assert_eq!(link_check(true, false, false), LinkCheck::Reject(NOT_ENCRYPTED));
        assert_eq!(link_check(true, false, true), LinkCheck::Reject(NOT_ENCRYPTED));
    }
}
