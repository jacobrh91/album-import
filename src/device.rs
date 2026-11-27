//! Talking to the iPhone over USB: connecting and copying files through AFC
//! (Apple File Conduit), which exposes the phone's `DCIM` and `PhotoData` folders.

use std::path::Path;

use anyhow::{Context, Result, anyhow};
use idevice::IdeviceService;
use idevice::afc::AfcClient;
use idevice::afc::opcode::AfcFopenMode;
use idevice::usbmuxd::{Connection, UsbmuxdAddr, UsbmuxdConnection};

pub struct Device {
    afc: AfcClient,
}

impl Device {
    /// Connect to a USB iPhone (the first one found, or the one with `udid`).
    pub async fn connect(udid: Option<&str>) -> Result<Self> {
        let mut mux = UsbmuxdConnection::default()
            .await
            .context("could not reach usbmuxd (is the phone plugged in?)")?;
        let devices = mux.get_devices().await?;
        let device = devices
            .iter()
            .filter(|d| d.connection_type == Connection::Usb)
            .find(|d| udid.is_none_or(|u| d.udid == u))
            .ok_or_else(|| {
                anyhow!("no iPhone found over USB; plug it in, unlock it and tap Trust")
            })?;

        let provider = device.to_provider(UsbmuxdAddr::default(), "album-import");
        let afc = AfcClient::connect(&provider).await.context(
            "could not open the phone's media service; unlock the phone and make sure \
             you tapped \"Trust This Computer\"",
        )?;
        Ok(Self { afc })
    }

    pub async fn exists(&mut self, path: &str) -> bool {
        self.afc.get_file_info(path).await.is_ok()
    }

    /// Stream one file from the phone to `dest`, returning the bytes copied.
    /// Writes to a `.partial` file first so an interrupted copy never leaves a
    /// half-written photo under its real name.
    pub async fn copy_file(&mut self, src: &str, dest: &Path) -> Result<u64> {
        let partial = dest.with_extension("partial");
        let mut remote = self.afc.open(src, AfcFopenMode::RdOnly).await?;
        let mut local = tokio::fs::File::create(&partial).await?;

        let copied = async {
            let n = tokio::io::copy(&mut remote, &mut local).await?;
            local.sync_all().await?;
            Ok::<_, anyhow::Error>(n)
        }
        .await;

        let bytes = match copied {
            Ok(n) => n,
            Err(e) => {
                let _ = tokio::fs::remove_file(&partial).await;
                return Err(e);
            }
        };
        remote.close().await?;
        tokio::fs::rename(&partial, dest).await?;
        Ok(bytes)
    }
}
