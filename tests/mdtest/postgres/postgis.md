# PostGIS

Geometries, geographies and their boxes, from `rules/postgres/extensions/postgis.inference.toml`,
once the schema runs `CREATE EXTENSION postgis`. psycopg returns a `geometry` or `geography`
value as hex-encoded EWKB text and a `box2d` or `box3d` as text, so each is a `str`; with
`psycopg.types.shapely.register_shapely`, set `GEOMETRY = "shapely.geometry.base.BaseGeometry"` in
`[tool.sqlty.types]`.

`schema.sql`:

```sql
CREATE EXTENSION postgis;
CREATE TABLE places (id int PRIMARY KEY, kind text NOT NULL, geom geometry(Point, 4326) NOT NULL, shape geometry, area geography NOT NULL, region geography(Polygon, 4326));
```

## Columns and operators

```sql
SELECT geom, shape, area, region FROM places
-- columns: geom: str (GEOMETRY(POINT, 4326))
-- columns: shape: str | None (GEOMETRY)
-- columns: area: str (GEOGRAPHY)
-- columns: region: str | None (GEOGRAPHY(POLYGON, 4326))

-- Bounding box operators compare the boxes of two shapes.
SELECT geom && shape AS overlaps, geom ~ geom AS contains, geom @ geom AS within, geom << geom AS left_of, geom ~= geom AS same_box, geom &&& geom AS overlaps_nd, area && region AS geography_overlaps FROM places
-- columns: overlaps: bool | None (BOOLEAN)
-- columns: contains: bool (BOOLEAN)
-- columns: within: bool (BOOLEAN)
-- columns: left_of: bool (BOOLEAN)
-- columns: same_box: bool (BOOLEAN)
-- columns: overlaps_nd: bool (BOOLEAN)
-- columns: geography_overlaps: bool | None (BOOLEAN)
-- rules: overlaps: postgres.postgis.bbox / postgres.postgis.bbox
-- rules: contains: postgres.postgis.bbox / postgres.postgis.bbox
-- rules: within: postgres.postgis.bbox / postgres.postgis.bbox
-- rules: left_of: postgres.postgis.bbox / postgres.postgis.bbox
-- rules: same_box: postgres.postgis.bbox / postgres.postgis.bbox
-- rules: overlaps_nd: postgres.postgis.bbox / postgres.postgis.bbox
-- rules: geography_overlaps: postgres.postgis.bbox-geography / postgres.postgis.bbox-geography

-- `<->` is NULL when a shape is empty; `<#>` compares boxes and is not.
SELECT geom <-> shape AS distance, area <-> region AS geography_distance, geom <#> geom AS box_distance, geom <<->> geom AS centroid_distance FROM places
-- columns: distance: float | None (DOUBLE)
-- columns: geography_distance: float | None (DOUBLE)
-- columns: box_distance: float (DOUBLE)
-- columns: centroid_distance: float | None (DOUBLE)
-- rules: distance: postgres.postgis.distance / postgres.postgis.distance
-- rules: geography_distance: postgres.postgis.distance-geography / postgres.postgis.distance-geography
-- rules: box_distance: postgres.postgis.box-distance / postgres.postgis.box-distance
-- rules: centroid_distance: postgres.postgis.distance / postgres.postgis.distance

SELECT id, geom <-> $1 AS distance FROM places WHERE geom && $2
-- params: 1: str (GEOMETRY)
-- params: 2: str (GEOMETRY)
```

## Measures and predicates

An area, length or perimeter of an empty shape is 0; a distance, bearing or coordinate of
one is NULL.

```sql
SELECT ST_Area(area) AS size, ST_Length(shape) AS length, ST_Perimeter(region) AS perimeter, ST_Distance(geom, shape) AS distance, ST_Distance(area, region) AS meters, ST_Azimuth(geom, geom) AS bearing, ST_X(geom) AS x, ST_XMin(geom) AS xmin, ST_Angle(geom, geom, geom) AS angle FROM places
-- columns: size: float (DOUBLE)
-- columns: length: float | None (DOUBLE)
-- columns: perimeter: float | None (DOUBLE)
-- columns: distance: float | None (DOUBLE)
-- columns: meters: float | None (DOUBLE)
-- columns: bearing: float | None (DOUBLE)
-- columns: x: float | None (DOUBLE)
-- columns: xmin: float | None (DOUBLE)
-- columns: angle: float | None (DOUBLE)
-- rules: size: postgres.postgis.measures / postgres.postgis.measures
-- rules: length: postgres.postgis.measures / postgres.postgis.measures
-- rules: perimeter: postgres.postgis.measures / postgres.postgis.measures
-- rules: distance: postgres.postgis.distances / postgres.postgis.distances
-- rules: meters: postgres.postgis.distances / postgres.postgis.distances
-- rules: bearing: postgres.postgis.distances / postgres.postgis.distances
-- rules: x: postgres.postgis.coordinates / postgres.postgis.coordinates
-- rules: xmin: postgres.postgis.coordinates / postgres.postgis.coordinates
-- rules: angle: postgres.postgis.distances / postgres.postgis.distances

SELECT ST_Intersects(geom, shape) AS hits, ST_DWithin(area, region, 1000) AS near, ST_IsValid(geom) AS valid, ST_SRID(geom) AS srid, ST_NPoints(geom) AS points, ST_NumPoints(shape) AS line_points, ST_NDims(geom) AS dims FROM places
-- columns: hits: bool | None (BOOLEAN)
-- columns: near: bool | None (BOOLEAN)
-- columns: valid: bool (BOOLEAN)
-- columns: srid: int (INT)
-- columns: points: int (INT)
-- columns: line_points: int | None (INT)
-- columns: dims: int (SMALLINT)
-- rules: hits: postgres.postgis.predicates / postgres.postgis.predicates
-- rules: near: postgres.postgis.predicates / postgres.postgis.predicates
-- rules: valid: postgres.postgis.predicates / postgres.postgis.predicates
-- rules: srid: postgres.postgis.counts / postgres.postgis.counts
-- rules: points: postgres.postgis.counts / postgres.postgis.counts
-- rules: line_points: postgres.postgis.part-counts / postgres.postgis.part-counts
-- rules: dims: postgres.postgis.dimensions / postgres.postgis.dimensions

SELECT id, ST_ClusterDBSCAN(geom, 1, 2) OVER () AS cluster FROM places
-- columns: id: int (INT)
-- columns: cluster: int | None (INT)
-- rules: id: - / -
-- rules: cluster: postgres.postgis.clusters / postgres.postgis.clusters
```

## Output

```sql
SELECT ST_AsText(geom) AS wkt, ST_AsGeoJSON(area) AS geojson, ST_GeometryType(geom) AS kind, ST_GeoHash(geom) AS hash, ST_AsKML(geom) AS kml, ST_AsBinary(geom) AS wkb FROM places
-- columns: wkt: str (TEXT)
-- columns: geojson: str (TEXT)
-- columns: kind: str (TEXT)
-- columns: hash: str | None (TEXT)
-- columns: kml: str | None (TEXT)
-- columns: wkb: bytes (BYTEA)
-- rules: wkt: postgres.postgis.text / postgres.postgis.text
-- rules: geojson: postgres.postgis.text / postgres.postgis.text
-- rules: kind: postgres.postgis.text / postgres.postgis.text
-- rules: hash: postgres.postgis.text-nullable / postgres.postgis.text-nullable
-- rules: kml: postgres.postgis.text-nullable / postgres.postgis.text-nullable
-- rules: wkb: postgres.postgis.binary / postgres.postgis.binary
```

## Constructors and processing

A function with a geography overload returns a geography for a geography argument.

```sql
SELECT ST_Buffer(geom, 1.0) AS buffered, ST_Buffer(area, 10) AS buffered_geography, ST_Transform(geom, 3857) AS projected, ST_SetSRID(ST_MakePoint(1, 2), 4326) AS point, ST_GeomFromText('POINT(1 2)') AS parsed, ST_GeogFromText('POINT(1 2)') AS parsed_geography, ST_PointFromText('POINT(1 2)') AS typed_point FROM places
-- columns: buffered: str (GEOMETRY)
-- columns: buffered_geography: str (GEOGRAPHY)
-- columns: projected: str (GEOMETRY)
-- columns: point: str (GEOMETRY)
-- columns: parsed: str (GEOMETRY)
-- columns: parsed_geography: str (GEOGRAPHY)
-- columns: typed_point: str | None (GEOMETRY)
-- rules: buffered: postgres.postgis.geometry / postgres.postgis.geometry
-- rules: buffered_geography: postgres.postgis.geography-processing / postgres.postgis.geography-processing
-- rules: projected: postgres.postgis.geometry / postgres.postgis.geometry
-- rules: point: postgres.postgis.geometry / postgres.postgis.geometry
-- rules: parsed: postgres.postgis.geometry / postgres.postgis.geometry
-- rules: parsed_geography: postgres.postgis.geography / postgres.postgis.geography
-- rules: typed_point: postgres.postgis.geometry-nullable / postgres.postgis.geometry-nullable

-- A part some shapes lack is NULL.
SELECT ST_StartPoint(shape) AS start, ST_ClosestPoint(geom, shape) AS closest, ST_ClosestPoint(area, region) AS closest_geography, Box2D(geom) AS box, Box3D(geom) AS box3, ST_MakeBox2D(geom, geom) AS made FROM places
-- columns: start: str | None (GEOMETRY)
-- columns: closest: str | None (GEOMETRY)
-- columns: closest_geography: str | None (GEOGRAPHY)
-- columns: box: str | None (BOX2D)
-- columns: box3: str | None (BOX3D)
-- columns: made: str (BOX2D)
-- rules: start: postgres.postgis.geometry-nullable / postgres.postgis.geometry-nullable
-- rules: closest: postgres.postgis.geometry-nullable / postgres.postgis.geometry-nullable
-- rules: closest_geography: postgres.postgis.geography-closest / postgres.postgis.geography-closest
-- rules: box: postgres.postgis.box2d / postgres.postgis.box2d
-- rules: box3: postgres.postgis.box3d / postgres.postgis.box3d
-- rules: made: postgres.postgis.make-box2d / postgres.postgis.make-box2d

-- A polygon `ST_Simplify` collapses, an empty point projected or intersected, or a geometry that
-- is not a point in `ST_PointInsideCircle` gives NULL.
SELECT ST_Simplify(shape, 10) AS simple, ST_Project(geom, 10, 0) AS projected, ST_Project(area, 10, 0) AS projected_geography, ST_PointInsideCircle(geom, 0, 0, 1) AS inside, ST_Intersection(area, area) AS common FROM places
-- columns: simple: str | None (GEOMETRY)
-- columns: projected: str | None (GEOMETRY)
-- columns: projected_geography: str | None (GEOGRAPHY)
-- columns: inside: bool | None (BOOLEAN)
-- columns: common: str | None (GEOGRAPHY)
-- rules: simple: postgres.postgis.geometry-nullable / postgres.postgis.geometry-nullable
-- rules: projected: postgres.postgis.geometry-nullable / postgres.postgis.geometry-nullable
-- rules: projected_geography: postgres.postgis.geography-closest / postgres.postgis.geography-closest
-- rules: inside: postgres.postgis.inside-circle / postgres.postgis.inside-circle
-- rules: common: postgres.postgis.geography-closest / postgres.postgis.geography-closest
```

## Aggregates

`ST_Extent`, `ST_3DExtent`, `ST_Union`, `ST_Collect` and `ST_MakeLine` are typed `str | None`
in either form, an aggregate of one argument or a function of two or of an array, since sqlty
does not tell the forms apart. Only `ST_Collect` counts as an aggregate for `GROUP BY`, as
MySQL's does.

```sql
SELECT kind, ST_Union(geom) AS merged, ST_Collect(geom) AS collected, ST_Extent(geom) AS extent, ST_3DExtent(geom) AS extent3 FROM places GROUP BY kind
-- columns: kind: str (TEXT)
-- columns: merged: str | None (GEOMETRY)
-- columns: collected: str | None (GEOMETRY)
-- columns: extent: str | None (BOX2D)
-- columns: extent3: str | None (BOX3D)
-- rules: kind: - / -
-- rules: merged: postgres.postgis.geometry-nullable / postgres.postgis.geometry-nullable
-- rules: collected: postgres.postgis.collect / postgres.postgis.collect
-- rules: extent: postgres.postgis.box2d / postgres.postgis.box2d
-- rules: extent3: postgres.postgis.box3d / postgres.postgis.box3d

SELECT kind, ST_MakeLine(geom, geom) AS line, ST_Union(ARRAY[geom, geom]) AS merged FROM places
-- columns: kind: str (TEXT)
-- columns: line: str | None (GEOMETRY)
-- columns: merged: str | None (GEOMETRY)
```

```python
from sqlty import SQL

a = SQL[tuple[str, str | None]]("--sql\nSELECT kind, ST_Collect(geom) AS collected FROM places GROUP BY kind")
# error: [ungrouped-column] "column `places.id` must appear in GROUP BY or be used in an aggregate function"
b = SQL[tuple[int, str | None]]("--sql\nSELECT id, ST_Collect(geom) AS collected FROM places")
```

## With `register_shapely`

```toml
[tool.sqlty.types]
GEOMETRY = "shapely.geometry.base.BaseGeometry"
```

```python
q = "--sql\nSELECT geom, ST_Buffer(geom, 1.0) FROM places"
# rewritten: import shapely.geometry.base
# rewritten: q = SQL[tuple[shapely.geometry.base.BaseGeometry, shapely.geometry.base.BaseGeometry]]("--sql\nSELECT geom, ST_Buffer(geom, 1.0) FROM places")
```

## Without `CREATE EXTENSION`

`schema.sql`:

```sql
CREATE TABLE places (id int PRIMARY KEY, label text NOT NULL);
```

```python
from sqlty import SQL

# error: [unknown-function] "function `st_astext` is not known to sqlty, so its result is untyped; it comes with `CREATE EXTENSION postgis`, which the schema lacks"
q = SQL[tuple[str]]("--sql\nSELECT ST_AsText(label) FROM places")
```
