pub(super) fn closest<'c>(name: &str, candidates: &[&'c str]) -> Option<&'c str> {
    let name = name.to_lowercase();
    let mut best: Option<(usize, &str)> = None;
    let mut tied = false;
    for &candidate in candidates {
        let lower = candidate.to_lowercase();
        let (short, long) = if name.len() < lower.len() {
            (&name, &lower)
        } else {
            (&lower, &name)
        };
        let contained = short.chars().count() >= 4 && long.contains(short.as_str());
        let length = long.chars().count();
        let apart = |distance: usize| 3 * distance > length && !contained;
        if apart(length - short.chars().count().min(length)) {
            continue;
        }
        let distance = distance(&name, &lower);
        if apart(distance) {
            continue;
        }
        match best {
            Some((least, _)) if distance == least => tied = true,
            Some((least, _)) if distance > least => {}
            _ => (best, tied) = (Some((distance, candidate)), false),
        }
    }
    best.filter(|_| !tied).map(|(_, candidate)| candidate)
}

pub(super) fn is_typo(name: &str, candidate: &str) -> bool {
    let (name, candidate) = (name.to_lowercase(), candidate.to_lowercase());
    3 * distance(&name, &candidate) <= name.chars().count().max(candidate.chars().count())
}

pub(super) fn misspelled<'c>(name: &str, candidates: &[&'c str]) -> Option<&'c str> {
    let name = name.to_lowercase();
    let mut best: Option<(usize, &str)> = None;
    let mut tied = false;
    for &candidate in candidates {
        let distance = distance(&name, &candidate.to_lowercase());
        match best {
            _ if distance > 2 => {}
            Some((least, _)) if distance == least => tied = true,
            Some((least, _)) if distance > least => {}
            _ => (best, tied) = (Some((distance, candidate)), false),
        }
    }
    best.filter(|_| !tied).map(|(_, candidate)| candidate)
}

fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let (mut before, mut above) = (vec![0; b.len() + 1], (0..=b.len()).collect::<Vec<usize>>());
    let mut row = before.clone();
    for i in 1..=a.len() {
        row.fill(i);
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            row[j] = (above[j] + 1).min(row[j - 1] + 1).min(above[j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                row[j] = row[j].min(before[j - 2] + 1);
            }
        }
        std::mem::swap(&mut before, &mut above);
        std::mem::swap(&mut above, &mut row);
    }
    above[b.len()]
}
