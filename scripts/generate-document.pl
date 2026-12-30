#!/usr/bin/env perl
# Writes a made-up Markdown document of short paragraphs for the measuring
# client: a town's lighthouse archive, invented here, nobody's own text.
# Deterministic, so a run can be repeated: `generate-document.pl <count>`.
use strict;
use warnings;

my $count = shift // 300;
srand(20261230);

my @subjects = (
    'The lighthouse keeper', 'The harbour clerk', 'A visiting cartographer',
    'The archive committee', 'The night ferry', 'The town council',
    'An apprentice glazier', 'The tide gauge', 'The oldest fisherman',
    'The schoolteacher', 'A travelling bookbinder', 'The lamp room',
);
my @verbs = (
    'recorded', 'repaired', 'questioned', 'measured', 'catalogued',
    'repainted', 'misplaced', 'copied', 'inspected', 'announced',
    'postponed', 'illustrated',
);
my @objects = (
    'the brass logbook', 'the storm shutters', 'the spare lenses',
    'the shipping ledger', 'the harbour charts', 'the fog bell',
    'the winter schedule', 'the salt-stained letters', 'the granite steps',
    'the weather vane', 'the kerosene stores', 'the visitors\' register',
);
my @whens = (
    'before the spring tide', 'during the long fog of March',
    'after the ferry was late', 'on the first clear night',
    'while the gulls nested', 'once the ice had gone',
    'the week the mail boat sank', 'before the lamp was electrified',
);
my @follow = (
    'Nobody wrote down why.', 'The entry runs to three pages.',
    'The ink has faded to brown.', 'It was never found again.',
    'The harbour master objected.', 'A sketch is pinned beside it.',
    'The margin notes are in pencil.', 'The date is almost illegible.',
    'Two copies survive.', 'The page smells of kerosene.',
);

print "# The Harrowgate Hollow Lighthouse Archive\n\n";
print "A made-up catalogue of a made-up archive, for measuring translation.\n\n";
my %seen;
my $written = 0;
while ($written < $count) {
    my $sentence = sprintf '%s %s %s %s.', $subjects[rand @subjects],
      $verbs[rand @verbs], $objects[rand @objects], $whens[rand @whens];
    $sentence .= ' ' . $follow[rand @follow] if rand() < 0.6;
    next if $seen{$sentence}++;
    print "$sentence\n\n";
    $written++;
}
