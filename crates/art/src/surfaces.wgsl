// lightseek's own surfaces, after `cityart::WATERFRONT`, which this calls. The
// contract is lightrender's `custom.wgsl`. The one slot is `art::WATERFRONT`.

fn custom_surface(s: CustomIn) -> CustomOut {
    return custom_waterfront(s);
}
