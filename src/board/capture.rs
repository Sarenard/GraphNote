use egui::{Context, Id};

fn pending_id() -> Id {
    Id::new("notesgraph-capture-pending")
}

pub(crate) fn begin(ctx: &Context) {
    ctx.data_mut(|data| data.insert_temp(pending_id(), false));
}

pub(crate) fn wait_for_asset(ctx: &Context) {
    ctx.data_mut(|data| {
        if data.get_temp::<bool>(pending_id()) == Some(false) {
            data.insert_temp(pending_id(), true);
        }
    });
}

pub(crate) fn pending(ctx: &Context) -> bool {
    ctx.data(|data| data.get_temp(pending_id()).unwrap_or(false))
}
