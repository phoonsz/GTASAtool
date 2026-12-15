//! data/carcols.dat: the game's colour table and the colour combinations each vehicle can spawn with. A vehicle
//! model marks its paintable materials with fixed colours, which the game replaces (DECISIONS 54).

/// Material colours that stand for the first, second, third and fourth paint colour.
const PAINT_MARKERS: [[u8; 3]; 4] = [[60, 255, 0], [255, 0, 175], [0, 255, 255], [255, 0, 255]];
/// Material colours that mark the head and tail lights; drawn white when the lights are off.
const LIGHT_MARKERS: [[u8; 3]; 4] = [[255, 175, 0], [0, 255, 200], [185, 255, 0], [255, 60, 0]];

/// One combination a vehicle can have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Combination {
    /// Indices into the colour table, 2 or 4 of them.
    pub indices: Vec<usize>,
    pub colours: Vec<[u8; 3]>,
}

/// The combinations carcols.dat lists for a model (any case), in file order. A car4 line wins over a car line.
pub fn combinations(text: &str, model: &str) -> Vec<Combination> {
    let mut table: Vec<[u8; 3]> = Vec::new();
    let (mut two, mut four) = (Vec::new(), Vec::new());
    let mut section = "";
    for raw in text.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        // Commas, and the dots some lines of the colour table have instead.
        let mut fields = line.split([',', '.', ' ', '\t']).filter(|f| !f.is_empty());
        let Some(first) = fields.next() else { continue };
        match first.to_ascii_lowercase().as_str() {
            "col" => section = "col",
            "car" => section = "car",
            "car4" => section = "car4",
            "end" => section = "",
            name if section == "col" => {
                let rgb: Vec<u8> = std::iter::once(name).chain(fields).take(3).filter_map(|f| f.parse().ok()).collect();
                if let Ok(rgb) = <[u8; 3]>::try_from(rgb) {
                    table.push(rgb);
                }
            }
            name if !section.is_empty() && name.eq_ignore_ascii_case(model) => {
                let indices: Vec<usize> = fields.filter_map(|f| f.parse().ok()).collect();
                let (list, size) = if section == "car4" { (&mut four, 4) } else { (&mut two, 2) };
                list.extend(indices.chunks_exact(size).map(<[usize]>::to_vec));
            }
            _ => {}
        }
    }
    let chosen: Vec<Vec<usize>> = if four.is_empty() { two } else { four };
    chosen
        .into_iter()
        .filter_map(|indices| {
            let colours = indices.iter().map(|&i| table.get(i).copied()).collect::<Option<Vec<_>>>()?;
            Some(Combination { indices, colours })
        })
        .collect()
}

/// What a material colour becomes under a combination. Other colours, and alpha, stay.
pub fn painted(colour: [u8; 4], paint: &Combination) -> [u8; 4] {
    let rgb = [colour[0], colour[1], colour[2]];
    let new = PAINT_MARKERS
        .iter()
        .position(|&m| m == rgb)
        .and_then(|i| paint.colours.get(i).copied())
        .or_else(|| LIGHT_MARKERS.contains(&rgb).then_some([255; 3]));
    new.map_or(colour, |[r, g, b]| [r, g, b, colour[3]])
}
