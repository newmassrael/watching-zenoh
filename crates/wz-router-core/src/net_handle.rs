// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A link-state graph read through whatever holds it, and the two readers a node has of the
//! graphs its router keeps: the locators a node advertised (`NodeLocators`, what a lifecycle
//! open dials) and the admin render of a graph (`LinkstateNetView`). The router holds each graph
//! as a field of a hat in its tables; a handle names the region, so neither reader knows how the
//! graph is held or which engine drives the router.

use alloc::rc::Rc;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::cell::RefCell;

use wz_routing_graph::{LinkstateNetwork, Zid};
use wz_session_core::zid_hex::zid_to_zenoh_hex;

/// A topology graph, read through whatever holds it: a single-task `RefCell`, a lock, the
/// router's tables, or the graph itself when nothing writes it. The method takes a closure and
/// not a guard because a guard would have to name the holder's lock type.
pub trait NetHandle {
    /// Run `f` over the graph, holding it for as long as `f` runs.
    fn with_net(&self, f: &mut dyn FnMut(&LinkstateNetwork));
}

/// A graph no one writes, such as the one-node graph of a region a node does not have.
impl NetHandle for LinkstateNetwork {
    fn with_net(&self, f: &mut dyn FnMut(&LinkstateNetwork)) {
        f(self)
    }
}

impl NetHandle for RefCell<LinkstateNetwork> {
    fn with_net(&self, f: &mut dyn FnMut(&LinkstateNetwork)) {
        f(&self.borrow())
    }
}

impl<T: NetHandle + ?Sized> NetHandle for Rc<T> {
    fn with_net(&self, f: &mut dyn FnMut(&LinkstateNetwork)) {
        (**self).with_net(f)
    }
}

impl<T: NetHandle + ?Sized> NetHandle for Arc<T> {
    fn with_net(&self, f: &mut dyn FnMut(&LinkstateNetwork)) {
        (**self).with_net(f)
    }
}

/// `f` over the graph `net` holds, answering what `f` answers.
pub fn read_net<R>(net: &(impl NetHandle + ?Sized), f: impl FnOnce(&LinkstateNetwork) -> R) -> R {
    let mut f = Some(f);
    let mut out = None;
    net.with_net(&mut |graph| {
        if let Some(f) = f.take() {
            out = Some(f(graph));
        }
    });
    out.expect("a graph handle runs the closure it is given")
}

/// The link-state graphs a node learns where its peers can be reached from: one for a peer, and
/// one per region for a router. Read-only: all it answers is the locators a node advertised.
///
/// Holds each graph by a [`NetHandle`] because that is how the router holds them, shared with
/// the threads that drive its faces, so this reads the graphs the floods populate rather than a
/// copy that could disagree with them.
#[derive(Clone)]
pub struct NodeLocators {
    nets: Vec<Arc<dyn NetHandle + Send + Sync>>,
}

impl NodeLocators {
    /// The locators of `nets`, in order.
    pub fn new(nets: Vec<Arc<dyn NetHandle + Send + Sync>>) -> Self {
        Self { nets }
    }

    /// The locators any graph holds for `zid`, in the order the graphs and the node's
    /// advertisement give them, each once, or `None` when no graph holds the node. Copied out,
    /// so a caller may send on a channel with no graph held.
    pub fn of(&self, zid: &Zid) -> Option<Vec<String>> {
        let mut found: Option<Vec<String>> = None;
        for net in &self.nets {
            let locators: Option<Vec<String>> = read_net(&**net, |graph| {
                graph.node_locators(zid).map(|locators| locators.to_vec())
            });
            if let Some(locators) = locators {
                let all = found.get_or_insert_with(Vec::new);
                for locator in locators {
                    if !all.contains(&locator) {
                        all.push(locator);
                    }
                }
            }
        }
        found
    }
}

/// A read-only handle to a link-state graph exposing only what an admin space renders of it: the
/// GraphViz DOT and the `route_successors` enumeration, each zid in the zenoh `ZenohId` hex an
/// admin client expects. Handed to an admin-queryable handler so it renders the live graph per
/// GET, through a handle that can only read.
pub struct LinkstateNetView<N = Arc<dyn NetHandle + Send + Sync>>(N);

impl<N: NetHandle> LinkstateNetView<N> {
    /// The render of the graph `net` holds.
    pub fn new(net: N) -> Self {
        Self(net)
    }

    /// The graph as GraphViz DOT with zenoh-hex node labels, the mirror of zenoh's
    /// `info(..)` = `net.dot()` (`net/runtime/adminspace.rs:753,773`).
    pub fn dot(&self) -> String {
        read_net(&self.0, |net| {
            net.dot_with(|z| zid_to_zenoh_hex(z.as_slice()))
        })
    }

    /// Every `(source, destination, successor)` triple, each zid in zenoh hex, the mirror of
    /// zenoh's `route_successors()` (`net/protocol/network.rs:1187`).
    pub fn route_successors_hex(&self) -> Vec<(String, String, String)> {
        read_net(&self.0, |net| {
            net.route_successors()
                .into_iter()
                .map(|(s, d, h)| {
                    (
                        zid_to_zenoh_hex(s.as_slice()),
                        zid_to_zenoh_hex(d.as_slice()),
                        zid_to_zenoh_hex(h.as_slice()),
                    )
                })
                .collect()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::ToString;
    use alloc::vec;
    use wz_routing_graph::WhatAmI;

    const NODE: [u8; 4] = [0x0a, 0x0b, 0x0c, 0x0d];

    fn graph_of(locators: &[&str]) -> LinkstateNetwork {
        let mut net = LinkstateNetwork::new(Zid::from_slice(&NODE), WhatAmI::Router);
        net.set_self_locators(locators.iter().map(|l| l.to_string()).collect());
        net
    }

    #[test]
    fn a_node_s_locators_are_read_from_every_graph_in_order_each_once() {
        let first: Arc<dyn NetHandle + Send + Sync> = Arc::new(graph_of(&["tcp/a:1", "tcp/b:2"]));
        let second: Arc<dyn NetHandle + Send + Sync> = Arc::new(graph_of(&["tcp/b:2", "tcp/c:3"]));
        let locators = NodeLocators::new(vec![first, second]);
        assert_eq!(
            locators.of(&Zid::from_slice(&NODE)),
            Some(vec![
                "tcp/a:1".to_string(),
                "tcp/b:2".to_string(),
                "tcp/c:3".to_string()
            ])
        );
    }

    #[test]
    fn a_node_no_graph_holds_has_no_locators() {
        let only: Arc<dyn NetHandle + Send + Sync> = Arc::new(graph_of(&["tcp/a:1"]));
        let locators = NodeLocators::new(vec![only]);
        assert_eq!(locators.of(&Zid::from_slice(&[0x01, 0x02])), None);
        assert_eq!(
            NodeLocators::new(Vec::new()).of(&Zid::from_slice(&NODE)),
            None
        );
    }

    #[test]
    fn a_graph_is_read_the_same_through_each_holder() {
        let node = Zid::from_slice(&NODE);
        let count = |net: &dyn NetHandle| {
            read_net(net, |graph| graph.node_locators(&node).map(<[String]>::len))
        };
        assert_eq!(count(&graph_of(&["tcp/a:1"])), Some(1));
        assert_eq!(
            count(&RefCell::new(graph_of(&["tcp/a:1", "tcp/b:2"]))),
            Some(2)
        );
        assert_eq!(count(&Rc::new(RefCell::new(graph_of(&[])))), None);
        assert_eq!(count(&Arc::new(graph_of(&["tcp/a:1"]))), Some(1));
    }

    #[test]
    fn a_view_names_each_node_by_its_zenoh_hex() {
        let view = LinkstateNetView::new(graph_of(&[]));
        assert!(view.dot().contains(&zid_to_zenoh_hex(&NODE)));
        assert!(
            view.route_successors_hex().is_empty(),
            "one node routes to no other"
        );
    }

    /// A zid shows as a key expression carries it, so the node a key names is the one a graph
    /// holds. The shapes are those a render byte by byte would get wrong: reversed, with a zero
    /// inside, and with one leading zero. Turned red by a `Zid` that shows its wire order.
    #[test]
    fn a_zid_displays_as_the_key_expression_renders_it() {
        for zid in [&NODE[..], &[0x1a, 0x2b, 0x0c], &[0x01, 0x00, 0x02], &[0x0f]] {
            assert_eq!(
                Zid::from_slice(zid).to_string(),
                zid_to_zenoh_hex(zid),
                "{zid:02x?}"
            );
        }
    }

    /// The node a key names in its own rendering is found in a graph, and the wire order of the same
    /// bytes, which reads as a zid too, names another node. Turned red by a key read in wire order.
    #[test]
    fn a_key_that_spells_the_wire_order_names_another_node() {
        use wz_session_core::zid_hex::zenoh_hex_to_zid;

        // No byte begins with a zero digit, which a key's zid does not either.
        let node = [0x1a, 0x2b, 0x3c];
        let mut net = LinkstateNetwork::new(Zid::from_slice(&node), WhatAmI::Router);
        net.set_self_locators(vec!["tcp/a:1".to_string()]);
        let net: Arc<dyn NetHandle + Send + Sync> = Arc::new(net);
        let locators = NodeLocators::new(vec![net]);
        let named = |hex: &str| {
            let zid = zenoh_hex_to_zid(hex).expect("a zid");
            locators.of(&Zid::from_slice(&zid))
        };
        assert_eq!(
            named(&zid_to_zenoh_hex(&node)),
            Some(vec!["tcp/a:1".to_string()])
        );
        let wire_order: String = node.iter().map(|byte| format!("{byte:02x}")).collect();
        assert_eq!(named(&wire_order), None);
    }
}
