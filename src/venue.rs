//! Import complete QuickFIX dictionaries or edit an isolated standard profile.
use crate::{Definition, Dictionary, Member, Message, Profile, Version};
use roxmltree::{Document, Node, ParsingOptions};
use std::collections::{BTreeMap, BTreeSet};

impl Profile {
    pub fn quickfix(version: Version, xml: &str) -> Result<Self, String> {
        let options = ParsingOptions {
            nodes_limit: 250_000,
            ..Default::default()
        };
        let document = Document::parse_with_options(xml, options).map_err(|e| e.to_string())?;
        let root = document.root_element();
        let begin = format!(
            "{}.{}.{}",
            root.attribute("type").unwrap_or("FIX"),
            attr(root, "major")?,
            attr(root, "minor")?
        );
        if !root.has_tag_name("fix")
            || begin != version.begin_string()
            || root.attribute("servicepack").unwrap_or("0") != "0"
        {
            return Err(format!("Expected {} dictionary", version.begin_string()));
        }
        let (fields, names) = read_fields(section(root, "fields")?)?;
        let components = read_components(root, &names)?;
        let messages = read_messages(section(root, "messages")?, &names)?;
        let lengths = data_lengths(&fields, &names)?;
        let dictionary = Dictionary {
            fields,
            components,
            messages,
            lengths,
            header: members(section(root, "header")?, &names, 0)?,
            trailer: members(section(root, "trailer")?, &names, 0)?,
        };
        dictionary.check()?;
        Ok(Self::new(version, dictionary, true))
    }

    pub fn derive(&self, edit: impl FnOnce(&mut Dictionary)) -> Result<Self, String> {
        let mut dictionary = self.dictionary().clone();
        edit(&mut dictionary);
        dictionary.check()?;
        Self::new(self.version, dictionary, true)
            .with_custom_tags(&self.custom_tags.iter().copied().collect::<Vec<_>>())
    }
}

type Fields = BTreeMap<u32, Definition>;
type TagNames<'a> = BTreeMap<&'a str, u32>;

fn read_fields<'a>(section: Node<'a, '_>) -> Result<(Fields, TagNames<'a>), String> {
    let mut names = BTreeMap::new();
    let mut fields = BTreeMap::new();
    for field in section.children().filter(Node::is_element) {
        if !field.has_tag_name("field") {
            return Err("Expected a field definition".into());
        }
        let tag = attr(field, "number")?
            .parse::<u32>()
            .map_err(|_| "Invalid tag")?;
        let name = attr(field, "name")?;
        if tag == 0 || fields.contains_key(&tag) || names.insert(name, tag).is_some() {
            return Err(format!("Duplicate or invalid field {name} ({tag})"));
        }
        let mut values = BTreeMap::new();
        for val in field.children().filter(Node::is_element) {
            let key = attr(val, "enum")?;
            let description = val.attribute("description").unwrap_or(key);
            if values
                .insert(key.to_owned(), description.to_owned())
                .is_some()
            {
                return Err(format!("Duplicate value for {name}"));
            }
        }
        fields.insert(
            tag,
            Definition {
                name: name.into(),
                kind: attr(field, "type")?.to_uppercase(),
                values,
            },
        );
    }

    Ok((fields, names))
}

fn read_components(
    root: Node<'_, '_>,
    names: &TagNames<'_>,
) -> Result<BTreeMap<String, Vec<Member>>, String> {
    let mut components = BTreeMap::new();
    if let Some(list) = root.children().find(|n| n.has_tag_name("components")) {
        for component in list.children().filter(Node::is_element) {
            let name = attr(component, "name")?;
            if components
                .insert(name.into(), members(component, names, 0)?)
                .is_some()
            {
                return Err(format!("Duplicate component {name}"));
            }
        }
    }

    Ok(components)
}

fn read_messages(
    section: Node<'_, '_>,
    names: &TagNames<'_>,
) -> Result<BTreeMap<String, Message>, String> {
    let mut messages = BTreeMap::new();
    for message in section.children().filter(Node::is_element) {
        let key = attr(message, "msgtype")?;
        let body = Message {
            name: attr(message, "name")?.into(),
            members: members(message, names, 0)?,
        };
        if messages.insert(key.into(), body).is_some() {
            return Err(format!("Duplicate message {key}"));
        }
    }

    Ok(messages)
}

fn data_lengths(fields: &Fields, names: &TagNames<'_>) -> Result<BTreeMap<u32, u32>, String> {
    let mut lengths = BTreeMap::new();
    for (&tag, def) in fields {
        if matches!(def.kind.as_str(), "DATA" | "XMLDATA") {
            let length = ["Length", "Len"]
                .iter()
                .find_map(|suffix| names.get(format!("{}{suffix}", def.name).as_str()));
            let length = length.ok_or_else(|| format!("Missing length for {}", def.name))?;
            lengths.insert(*length, tag);
        }
    }

    Ok(lengths)
}

fn attr<'a>(node: Node<'a, '_>, name: &str) -> Result<&'a str, String> {
    node.attribute(name)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("Missing {name} on {}", node.tag_name().name()))
}
fn section<'a, 'b>(node: Node<'a, 'b>, name: &str) -> Result<Node<'a, 'b>, String> {
    let mut children = node.children().filter(|n| n.has_tag_name(name));
    let child = children.next().ok_or_else(|| format!("Missing {name}"))?;
    if children.next().is_some() {
        return Err(format!("Duplicate {name}"));
    }
    Ok(child)
}
fn members(
    node: Node<'_, '_>,
    tags: &BTreeMap<&str, u32>,
    depth: usize,
) -> Result<Vec<Member>, String> {
    if depth > 32 {
        return Err("Too many nested groups".into());
    }
    let mut result = vec![];
    for child in node.children().filter(Node::is_element) {
        let name = attr(child, "name")?;
        let required = match attr(child, "required")? {
            "Y" => true,
            "N" => false,
            _ => return Err(format!("Invalid required flag for {name}")),
        };
        let tag = || {
            tags.get(name)
                .copied()
                .ok_or_else(|| format!("Undefined field {name}"))
        };
        result.push(match child.tag_name().name() {
            "component" => Member::Component(name.into(), required),
            "group" => Member::Group(tag()?, required, members(child, tags, depth + 1)?),
            "field" => Member::Field(tag()?, required),
            other => return Err(format!("Unknown member {other}")),
        });
    }
    Ok(result)
}

impl Dictionary {
    fn check(&self) -> Result<(), String> {
        if self.messages.is_empty() || self.fields.is_empty() {
            return Err("Empty dictionary".into());
        }
        let mut names = BTreeSet::new();
        for (&tag, field) in &self.fields {
            if tag == 0 || !names.insert(&field.name) {
                return Err(format!("Invalid field {tag}"));
            }
            if !crate::value::known_type(&field.kind) {
                return Err(format!("Unsupported type {}", field.kind));
            }
            if matches!(field.kind.as_str(), "DATA" | "XMLDATA")
                && !self.lengths.values().any(|&v| v == tag)
            {
                return Err(format!("Missing length for {tag}"));
            }
        }
        for (length, data) in &self.lengths {
            if !self
                .fields
                .get(length)
                .is_some_and(|f| matches!(f.kind.as_str(), "LENGTH" | "INT"))
                || !self
                    .fields
                    .get(data)
                    .is_some_and(|f| matches!(f.kind.as_str(), "DATA" | "XMLDATA"))
            {
                return Err(format!("Invalid length pair {length}/{data}"));
            }
        }
        let sections = self
            .components
            .values()
            .chain(self.messages.values().map(|m| &m.members))
            .chain([&self.header, &self.trailer]);
        let mut budget = 1_000_000;
        for list in sections {
            self.check_list(list, &mut vec![], &mut budget)?
        }
        Ok(())
    }

    fn check_list<'a>(
        &'a self,
        list: &'a [Member],
        stack: &mut Vec<&'a str>,
        budget: &mut usize,
    ) -> Result<(), String> {
        if stack.len() > 32 {
            return Err("Too many nested references".into());
        }
        for member in list {
            *budget = budget.checked_sub(1).ok_or("Dictionary expansion limit")?;
            match member {
                Member::Component(name, _) => {
                    if stack.contains(&name.as_str()) {
                        return Err(format!("Component cycle at {name}"));
                    }
                    let children = self
                        .components
                        .get(name)
                        .ok_or_else(|| format!("Undefined component {name}"))?;
                    stack.push(name);
                    self.check_list(children, stack, budget)?;
                    stack.pop();
                }
                Member::Group(tag, _, _) | Member::Field(tag, _)
                    if !self.fields.contains_key(tag) =>
                {
                    return Err(format!("Undefined tag {tag}"));
                }
                Member::Group(tag, _, children) => {
                    if children.is_empty() {
                        return Err(format!("Empty group {tag}"));
                    }
                    stack.push("");
                    self.check_list(children, stack, budget)?;
                    stack.pop();
                }
                _ => {}
            }
        }
        Ok(())
    }
}
