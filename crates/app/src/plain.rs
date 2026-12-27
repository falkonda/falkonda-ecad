//! What the checks find, in words that need no other program to be understood. KiCad's own words stand below
//! them once a mistake is open, so that one can look them up.

use crate::facts::connected;
use ecad_drc::Kind as OnBoard;
use ecad_erc::Kind as OnPage;

/// What is wrong on a page.
pub(crate) fn on_page(kind: OnPage) -> &'static str {
    use OnPage::*;
    match kind {
        DuplicateSheetNames => "Two sheets have the same name",
        EndpointOffGrid => "Pin or wire beside the grid",
        PinNotConnected => "Pin is not connected",
        PinNotDriven => "Input gets no signal",
        PowerPinNotDriven => "Nothing says where this supply comes from",
        DuplicatePins => "Two pins with one number are on different nets",
        WiredImplicitPower => "Hidden supply pin is joined twice, by a wire and by its name",
        PinToPin => "Two pins work against each other",
        HierLabelMismatch => "Sheet and page don't have the same connections",
        FourWayJunction => "Four wires meet in one point",
        LabelMultipleWires => "Label lies on more than one wire",
        NoConnectConnected => "Pin is marked as unused, but connected",
        NoConnectDangling => "“Not used” mark without a pin",
        LabelDangling => "Label is not on a wire",
        IsolatedPinLabel => "Nothing else has the name of this label",
        SimilarLabels => "Two names differ only in capital letters",
        SimilarPower => "Two supplies differ only in capital letters",
        SimilarLabelAndPower => "Label and supply differ only in capital letters",
        SingleGlobalLabel => "Label for all sheets is there only once",
        SameLocalGlobalLabel => "One name for this sheet and for all sheets",
        SameLocalGlobalPower => "One supply name for this sheet and for all sheets",
        DifferentUnitFootprint => "Halves of one part have different footprints",
        DifferentUnitNet => "Halves of one part put a shared pin on different nets",
        BusDefinitionConflict => "A bus has different lines on different sheets",
        MultipleNetNames => "One net has several names",
        NetNotBusMember => "Net doesn't belong to the bus it is drawn on",
        BusToBusConflict => "Two buses are joined that have no line in common",
        BusToNetConflict => "A bus is joined to a single wire",
        GroundPinNotGround => "Ground pin is not on ground",
        StackedPinName => "Name of a pin looks like a list of pins",
        FieldNameWhitespace => "Name of a field begins or ends with a space",
        EmptyLabelName => "Label without a name",
        EmptyPowerValue => "Power symbol without a name",
        DuplicateSheetSuffix => "Copies of a sheet give their parts the same names",
        RefSuffixMismatch => "Name of a part doesn't fit its sheet",
        PinMapBadPad => "Pin leads to a pad that the footprint doesn't have",
        PinMapUnmappedPin => "Connected pin has no pad on the footprint",
        PinMapDuplicatePad => "Two pins lead to one pad",
        PinMapStalePin => "A pad is meant for a pin that is gone",
        UnresolvedVariable => "Text with a variable that nobody knows",
        UndefinedNetclass => "Net class doesn't exist",
        SimulationModelIssue => "Model for the simulation has a fault",
        WireDangling => "Wire leads nowhere",
        LibSymbolIssues => "Symbol is not in the libraries",
        LibSymbolMismatch => "Symbol differs from the one in the library",
        LibPartNotReleased => "Part of the team library is not released",
        FootprintLinkIssues => "Footprint is not in the libraries",
        FootprintFilter => "Footprint is none of those that the symbol wants",
        Unannotated => "Part has no number yet",
        ExtraUnits => "Part has more units than its symbol",
        MissingUnit => "A unit of this part is on no page",
        MissingInputPin => "Inputs of this part are on no page",
        MissingBidiPin => "Pins of this part are on no page",
        MissingPowerPin => "Supply pins of this part are on no page",
        UnitValueMismatch => "Halves of one part have different values",
        DuplicateReference => "Two parts have the same name",
        BusEntryNeeded => "Wire and bus need a slanted entry between them",
        UnconnectedWireEndpoint => "One end of a wire hangs free",
        VariantSymbolInvalid => "Symbol of a variant is not in the libraries",
        VariantSymbolIncompatible => "Symbol of a variant has other pins",
        other => other.title(),
    }
}

/// What is wrong on a board.
pub(crate) fn on_board(kind: OnBoard) -> &'static str {
    use OnBoard::*;
    match kind {
        UnconnectedItems => "Connection is missing",
        ShortingItems => "Two nets touch",
        ItemsNotAllowed => "Something lies where a rule forbids it",
        TextOnEdgeCuts => "Text on the layer of the board's edge",
        Clearance => "Copper too close to other copper",
        Creepage => "Way along the surface is too short",
        TracksCrossing => "Tracks of two nets cross",
        CopperEdgeClearance => "Copper too close to the edge of the board",
        IsolatedCopper => "Piece of copper that is joined to nothing",
        StarvedThermal => "Pad is joined weakly to the copper around it",
        ViaDangling => "Via joins nothing on one side",
        TrackDangling => "Track ends nowhere",
        HoleToHole => "Holes too close to each other",
        HolesCoLocated => "Two holes in the same place",
        HoleClearance => "Copper too close to a hole",
        TrackWidth => "Track is too narrow or too wide",
        TrackAngle => "Track bends too sharply",
        TrackSegmentLength => "Piece of a track is too short or too long",
        AnnularWidth => "Ring of copper around a hole is too thin",
        ConnectionWidth => "Copper gets too narrow",
        DrillOutOfRange => "Hole is too small or too large",
        ViaDiameter => "Via is too small or too large",
        Padstack => "Pad is made in an odd way",
        PadstackInvalid => "Pad can't be made like this",
        MicroviaDrillOutOfRange => "Hole of a microvia is too small or too large",
        MalformedMicroviaStackSpan => "Stacked microvias don't meet",
        MicroviaStackNotFilled => "Microvia on a microvia that is not filled",
        MicroviaStackDepth => "Too many microvias on each other",
        HoleAspectRatio => "Hole is too deep for its width",
        MicroviaCrossesCore => "Microvia goes through the core",
        MicroviaSpansDielectrics => "Microvia goes through more than one layer",
        CourtyardsOverlap => "Parts stand in each other's way",
        MissingCourtyard => "Footprint doesn't say how much room it needs",
        MalformedCourtyard => "The room that a footprint needs is not a closed shape",
        PthInsideCourtyard => "Hole under another part",
        NpthInsideCourtyard => "Screw hole under another part",
        ItemOnDisabledLayer => "Something lies on a layer that the board doesn't have",
        InvalidOutline => "Edge of the board is not closed",
        MissingFootprint => "Part of the schematic is not on the board",
        DuplicateFootprints => "Two parts have the same name",
        ExtraFootprint => "Part is not in the schematic",
        NetConflict => "Pad is connected in another way than in the schematic",
        FootprintSymbolMismatch | FootprintSymbolFieldMismatch => {
            "Part differs from the schematic"
        }
        FootprintFiltersMismatch => "Footprint is none of those that the symbol wants",
        FootprintTypeMismatch => "Pads don't fit the way the part is soldered",
        LibFootprintIssues => "Footprint is not in the libraries",
        LibFootprintMismatch => "Footprint differs from the one in the library",
        ThroughHolePadWithoutHole => "Pad for a wire has no hole",
        Footprint => "Footprint has a fault",
        FootprintScaledWithPads => "Footprint was made larger or smaller, the real part is not",
        UnresolvedVariable => "Text with a variable that nobody knows",
        CopperSliver => "Thin sliver of copper that can come off",
        SolderMaskBridge => "No mask between two nets",
        SilkOverCopper => "Print is cut off at a pad",
        SilkEdgeClearance => "Print is cut off at the edge of the board",
        SilkOverlap => "Print lies on other print",
        TextHeight => "Text is too small or too large",
        LineWidth => "Line of a text is too thin or too thick",
        LengthOutOfRange => "Track is too short or too long",
        NetChainStubLength => "Branch of a signal is too short or too long",
        NetChainReturnPath => "Signal has no whole copper area beside it",
        NetChainTuningProfiles => "Pieces of one signal are tuned in different ways",
        other => other.title(),
    }
}

/// The net that a report names with an item, as in "Track [GND] on F.Cu, length 3.2 mm".
pub(crate) fn net_in(name: &str) -> Option<String> {
    let (_, after) = name.split_once(" [")?;
    let ends = ["] on ", "] of ", "]"];
    let (net, _) = ends.iter().find_map(|end| after.split_once(end))?;
    (net != "<no net>").then(|| connected(net).into_owned())
}

/// What a report calls an item, as one would say it: "Symbol U2 Pin 5 [VIN, Power input, Line]" is
/// "U2, pin 5 VIN".
pub(crate) fn item(name: &str) -> String {
    let brackets = |s: &str| {
        let (before, after) = s.split_once(" [")?;
        let (inside, after) = after.split_once(']')?;
        Some((before.to_owned(), inside.to_owned(), after.trim_start().to_owned()))
    };
    let quoted = |s: &str| s.trim_matches('\'').to_owned();
    if let Some(rest) = name.strip_prefix("Symbol ") {
        let Some((before, inside, _)) = brackets(rest) else { return rest.to_owned() };
        let mut names = inside.split(", ");
        let Some((part, pin)) = before.split_once(' ') else {
            // Nobody sees the names of power symbols.
            return if before.starts_with('#') { inside } else { before };
        };
        // The kind and the shape of a pin follow its name, if it has one.
        let own = if inside.matches(", ").count() > 1 { names.next().unwrap_or("") } else { "" };
        if part.starts_with('#') {
            return format!("Power symbol {own}").trim_end().to_owned();
        }
        let mut pin = pin.to_owned();
        pin[..1].make_ascii_lowercase();
        let own = if own.is_empty() || own == "~" { String::new() } else { format!(" {own}") };
        return format!("{part}, {pin}{own}");
    }
    for (start, plain) in [
        ("Global Label ", "Label "),
        ("Hierarchical Label ", "Label "),
        ("Label ", "Label "),
        ("Hierarchical Sheet Pin ", "Sheet pin "),
        ("Hierarchical Sheet ", "Sheet "),
    ] {
        if let Some(rest) = name.strip_prefix(start) {
            return format!("{plain}{}", quoted(rest));
        }
    }
    if let Some(rest) = name.strip_prefix("Vertical ").or(name.strip_prefix("Horizontal ")) {
        return rest.replace("length ", "");
    }
    if let Some(part) = name.strip_prefix("Footprint ").filter(|p| !p.contains(' ')) {
        return part.to_owned();
    }
    if let Some(rest) = name.strip_prefix("Reference field of ") {
        return format!("Name of {rest}");
    }
    if let Some((what, rest)) = name.split_once(" field of ") {
        return format!("{what} of {}", rest.split(" (").next().unwrap_or(rest));
    }
    let pad = name.strip_prefix("PTH pad ").or(name.strip_prefix("Pad "));
    if let Some((before, net, after)) = pad.and_then(|p| brackets(&format!(" {p}"))) {
        let part = after.strip_prefix("of ").unwrap_or(&after);
        let part = part.split(" on ").next().unwrap_or(part);
        let number = before.trim();
        let net = if net == "<no net>" { "not connected".to_owned() } else { connected(&net).into_owned() };
        let pad = if number.is_empty() { "a pad".to_owned() } else { format!("pad {number}") };
        // A net that is named after this very pad says nothing more.
        if net.strip_prefix(part).is_some_and(|n| n.starts_with(" pin ") && n.ends_with(&format!("({number})"))) {
            return format!("{part}, {pad}");
        }
        return format!("{part}, {pad}, {net}");
    }
    for (theirs, ours) in [
        ("NPTH pad of ", "Hole of "),
        ("PCB text box ", "Text box "),
        ("PCB text ", "Text "),
        ("Footprint text of ", "Text of "),
        ("Rule Area ", "Keep-out area "),
        ("Rule area ", "Keep-out area "),
    ] {
        if let Some(rest) = name.strip_prefix(theirs) {
            return format!("{ours}{}", in_plain_layers(rest));
        }
    }
    match name {
        "PCB" => return "The board".to_owned(),
        "Reference Image" => return "Picture".to_owned(),
        _ => {}
    }
    let (what, net, after) = brackets(name).unwrap_or_else(|| {
        let (what, rest) = name.split_once(' ').unwrap_or((name, ""));
        (what.to_owned(), String::new(), rest.to_owned())
    });
    let what = what.replace("Zone", "Area").replace(" (arc)", "");
    let what = if what == "Segment" { "Line".to_owned() } else { what };
    // A via goes through all layers, mostly.
    let after = if what == "Via" { "" } else { after.split(", priority").next().unwrap_or("") };
    let after = in_plain_layers(&after.replace("length ", "").replace(" - ", " to "));
    let net = match net.as_str() {
        "" => String::new(),
        // Drawings have none, mostly.
        "<no net>" if ["Track", "Via", "Area"].iter().any(|w| what.starts_with(w)) => {
            " without a net".to_owned()
        }
        "<no net>" => String::new(),
        net => format!(" {}", connected(net)),
    };
    format!("{what}{net} {after}").trim_end().to_owned()
}

/// A layer in the words of the list of layers, and a length without zeros at its end.
fn plain_layer(name: &str) -> String {
    let inner = name.strip_prefix("In").and_then(|l| l.strip_suffix(".Cu"));
    if let Some(n) = inner.filter(|n| n.parse::<u8>().is_ok()) {
        return format!("inner {n}");
    }
    if let Some(mm) = name.strip_suffix(" mm").and_then(|n| n.parse::<f64>().ok()) {
        return format!("{mm} mm");
    }
    let of_side = [("F.", "the front"), ("B.", "the back")]
        .iter()
        .find_map(|(sign, side)| Some((side, name.strip_prefix(sign)?)));
    let kind = of_side.and_then(|(side, kind)| {
        Some((side, match kind {
            "Cu" => "",
            "Silkscreen" => " print",
            "Mask" => " mask",
            "Paste" => " paste",
            "Adhesive" => " glue",
            "Courtyard" => " room",
            "Fab" => " assembly",
            _ => return None,
        }))
    });
    match (kind, name) {
        (Some((side, kind)), _) => format!("{side}{kind}"),
        (None, "Edge.Cuts") => "the board edge".to_owned(),
        _ => name.to_owned(),
    }
}

/// The layer as in the list of layers: "on F.Cu, 3 mm" is "on the front, 3 mm".
fn in_plain_layers(text: &str) -> String {
    let Some(start) = text.find("on ").filter(|i| *i == 0 || text[..*i].ends_with(' ')) else {
        return text.to_owned();
    };
    let (before, rest) = text.split_at(start + 3);
    let several = |part: &str| {
        let to = |p: &str| p.split(" to ").map(plain_layer).collect::<Vec<_>>().join(" to ");
        part.split(" and ").map(to).collect::<Vec<_>>().join(" and ")
    };
    let parts: Vec<String> = rest.split(", ").map(several).collect();
    format!("{before}{}", parts.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn items_have_names_as_one_says_them() {
        for (theirs, ours) in [
            ("Symbol U2 Pin 5 [VIN, Power input, Line]", "U2, pin 5 VIN"),
            ("Symbol U2 Pin 5 [Passive, Line]", "U2, pin 5"),
            ("Symbol #PWR122 Hidden pin 1 [VPP, Power input, Line]", "Power symbol VPP"),
            ("Symbol R1 [R]", "R1"),
            ("Global Label 'SDA'", "Label SDA"),
            ("Vertical Wire, length 2.54 mm", "Wire, 2.54 mm"),
            ("Footprint R1", "R1"),
            ("Reference field of R1", "Name of R1"),
            ("PTH pad 1 [GND] of J1", "J1, pad 1, GND"),
            ("Pad 2 [<no net>] of U1 on F.Cu", "U1, pad 2, not connected"),
            ("Track [GND] on F.Cu, length 3.2 mm", "Track GND on the front, 3.2 mm"),
            ("Track [Net-(D1-A)] on In2.Cu, length 3.2 mm", "Track D1 pin A on inner 2, 3.2 mm"),
            ("Track (arc) [GND] on B.Cu, length 3.2 mm", "Track GND on the back, 3.2 mm"),
            ("Pad 27 [Net-(IC29-GL-Pad27)] of IC29 on F.Cu", "IC29, pad 27"),
            ("Track [GND] on L2GND, length 3.2 mm", "Track GND on L2GND, 3.2 mm"),
            ("Via [GND] on F.Cu - B.Cu", "Via GND"),
            ("Zone [GND] on F.Cu, priority 0", "Area GND on the front"),
            ("Segment on F.Silkscreen", "Line on the front print"),
            ("Segment of J10 on B.Silkscreen", "Line of J10 on the back print"),
            ("Track [<no net>] on F.Cu, length 40.0000 mm", "Track without a net on the front, 40 mm"),
            ("Polygon [<no net>] of A1 on F.Cu", "Polygon of A1 on the front"),
            ("Rectangle [GND] on B.Cu", "Rectangle GND on the back"),
            ("Zone 'main' [GND] on F.Cu and In1.Cu, priority 2", "Area 'main' GND on the front and inner 1"),
            ("Rule Area on F.Cu, In1.Cu and 2 more", "Keep-out area on the front, inner 1 and 2 more"),
            ("NPTH pad of J12", "Hole of J12"),
            ("PCB text 'rev 2' on F.Mask", "Text 'rev 2' on the front mask"),
            ("Blind via [GND] on F.Cu - In1.Cu", "Blind via GND on the front to inner 1"),
        ] {
            assert_eq!(item(theirs), ours);
        }
    }

    #[test]
    fn the_net_of_an_item_is_found() {
        let net = |name| net_in(name);
        assert_eq!(net("Track [/D[0]] on F.Cu, length 3.2 mm").as_deref(), Some("D[0]"));
        assert_eq!(net("Pad 2 [GND] of U1 on F.Cu").as_deref(), Some("GND"));
        assert_eq!(net("Pad 2 [<no net>] of U1 on F.Cu"), None);
        assert_eq!(net("Footprint R1"), None);
    }

    #[test]
    fn no_kind_keeps_the_words_of_a_specialist() {
        let odd = ["violation", "dangling", "Hierarchical", "courtyard", "annular", "Silkscreen"];
        for title in OnBoard::ALL.iter().map(|k| on_board(*k)) {
            assert!(!odd.iter().any(|w| title.contains(w)), "{title}");
        }
        for title in OnPage::ALL.iter().map(|k| on_page(*k)) {
            assert!(!odd.iter().any(|w| title.contains(w)), "{title}");
        }
    }
}
