use webview2_com::{
    take_pwstr, ContextMenuRequestedEventHandler, CustomItemSelectedEventHandler,
    Microsoft::Web::WebView2::Win32::*,
};
use windows::core::{Interface, Result};
use wry::WebViewExtWindows;

pub fn install(view: &wry::WebView, send: impl Fn(String) + Clone + 'static) -> Result<()> {
    unsafe {
        let core: ICoreWebView2_11 = view.controller().CoreWebView2()?.cast()?;
        let environment: ICoreWebView2Environment9 = view.environment().cast()?;
        let handler = ContextMenuRequestedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            let target = args.ContextMenuTarget()?;
            let mut raw = Default::default();
            target.FrameUri(&mut raw)?;
            let Ok(uri) = url::Url::parse(&take_pwstr(raw)) else {
                return Ok(());
            };
            if uri.origin().ascii_serialization() != "https://player.twitch.tv" {
                return Ok(());
            }
            let Some((_, login)) = uri.query_pairs().find(|(key, _)| key == "channel") else {
                return Ok(());
            };
            let mut point = Default::default();
            args.Location(&mut point)?;
            let payload = serde_json::json!({"x":point.x,"y":point.y,"login":login});
            let item = environment.CreateContextMenuItem(
                &windows::core::HSTRING::from(crate::locale::tr("Stream actions…")),
                None,
                COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_COMMAND,
            )?;
            let send = send.clone();
            item.add_CustomItemSelected(&CustomItemSelectedEventHandler::create(Box::new(move |_, _| {
                send(format!("window.dispatchEvent(new CustomEvent('cw-player-menu',{{detail:{payload}}}))"));
                Ok(())
            })), &mut 0)?;
            let items = args.MenuItems()?;
            let mut count = 0;
            items.Count(&mut count)?;
            items.InsertValueAtIndex(count, &item)?;
            Ok(())
        }));
        core.add_ContextMenuRequested(&handler, &mut 0)
    }
}
