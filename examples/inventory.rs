//! Prints what QuickDeck makes of the devices on this PC. Reads only.
//! Instance IDs are left out because they can contain serial numbers.

use quickdeck::{inventory, win};

fn main() {
    let scan = win::devices::scan().expect("list devices");
    println!(
        "{} nodes, {} containers",
        scan.nodes.len(),
        scan.containers.len()
    );
    for d in inventory::group(&scan, &[]) {
        let mark = if d.everyday { ' ' } else { '-' };
        println!(
            "{mark} {:?} | {} | {:?} | {:?} | {:?}",
            d.category, d.name, d.connection, d.status, d.manufacturer
        );
        if !d.everyday {
            continue;
        }
        let container = d
            .key
            .strip_prefix("container:")
            .and_then(|c| scan.containers.get(c));
        if let Some(c) = container {
            println!("      Windows categories: {:?}", c.categories);
        }
        for n in &d.nodes {
            println!(
                "      {:?} {:?} maker={:?} bus={:?}",
                n.class, n.name, n.manufacturer, n.bus_name
            );
        }
    }
}
