#!/bin/sh
# Judge a smoke run of bench: every text answered, on the CPU, and the
# answers are Japanese (the document is English).
#
#   scripts/check-smoke.sh <bench --out dir> <texts>
set -eu
out=$1; texts=$2
perl -MJSON::PP -CSD -e '
  my ($out, $texts) = @ARGV;
  my @problems;
  open my $summary, "<", "$out/summary.jsonl" or die "no summary in $out";
  my %seen;
  while (<$summary>) {
    my $record = eval { decode_json($_) } or next;
    $seen{backend} = $record->{engine}{backend} if $record->{engine};
    next unless defined $record->{run};
    $seen{$record->{run}} = $record;
    push @problems, "run $record->{run} answered $record->{texts} texts, not $texts" if $record->{texts} != $texts;
    push @problems, "run $record->{run} had $record->{failed} failures" if $record->{failed};
  }
  push @problems, "the engine answered on \"$seen{backend}\", not the CPU" unless ($seen{backend} // "") eq "cpu";
  push @problems, "no page run in the summary" unless $seen{1};
  push @problems, "no all-in-one run in the summary" unless $seen{"all-in-one"};
  for my $file ("$out/engine-run1.txt", "$out/engine-all-in-one.txt") {
    local $/; open my $in, "<", $file or do { push @problems, "no $file"; next };
    my $body = <$in>;
    my @answers = grep { /\S/ } split /\n\n/, $body;
    push @problems, "$file holds " . scalar(@answers) . " answers, not $texts" if @answers != $texts;
    push @problems, "$file holds an error" if $body =~ /<error: /;
    push @problems, "$file holds no Japanese" unless $body =~ /[\x{3040}-\x{30ff}\x{4e00}-\x{9fff}]/;
  }
  if (@problems) { print STDERR "check-smoke: $_\n" for @problems; exit 1 }
  print "check-smoke: $texts texts answered on the CPU, in Japanese\n";
' "$out" "$texts"
head -c 600 "$out/engine-run1.txt"
