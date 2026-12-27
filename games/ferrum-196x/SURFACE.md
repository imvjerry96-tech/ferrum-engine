## Actors
  AmbientSound                Something that is heard from a place in the level
  DirectionalLight            The sun
  LabelActor                  A text or picture that is seen at a place in the level
  ParticleActor               An effect in the level, or one that the game sets off
  PhysicsConstraint           A hinge, a hook, a rope or a spring that holds two actors together
  PlayerStart                 Where the player's pawn appears
  PointLight                  A light bulb
  PostProcessVolume           Exposure, bloom and other settings of the final image
  SkeletalMeshActor           A mesh with joints that plays its movements by itself
  SkyAtmosphere               Sky and fog
  SpotLight                   A lamp that shines one way
  StaticMeshActor             A mesh placed in the level: floors, walls, crates
  TerrainActor                Hills and valleys with everything that grows on them
## Parts
  BoxTrigger                  Invisible box that reports what enters and leaves it
  Camera                      The player sees through the one on their pawn
  Capsule                     Upright capsule: the body of a character
  CharacterMovement           Walks, jumps, climbs steps and slides along walls
  Cloth                       A grid of points joined by springs, pinned along its top row
  Decal                       A thin plate pinned to a surface, fading by shrinking
  DirectionalLight            Sunlight
  Label                       Shows a widget wherever the component is seen on the screen: a name above a head, a hint beside a lever
  Particles                   Fire, smoke, sparks or dust, as an effect file describes them
  PhysicsConstraint           Holds two actors together: a door and its frame, a lamp and the ceiling, the planks of a bridge
  PointLight                  A lamp that shines in all directions
  PostProcess                 Settings of the final image
  Scene                       A bare transform to attach things to
  SkeletalMesh                A mesh with joints, moved by a motion file or a single clip
  SkyAtmosphere               Physically based sky, plus fog that thickens towards the ground
  Socket                      Attached to a `SkeletalMesh`, follows one of its joints and carries along whatever is attached to it: a lamp in a hand, a hat on a head
  Speaker                     Gives off a sound for as long as it is there: a fire, a motor, a brook
  SpotLight                   A lamp that shines into a cone along the component's forward axis
  SpringArm                   Holds whatever is attached to it at a distance behind its origin, and pulls it closer when something is in the way
  StaticMesh                  A rigid mesh
  Terrain                     A landscape with everything that grows on it, as a terrain file describes it
  WaterSurface                A sheet of water that moves: waves run across it and the renderer sees them
  WaterZone                   Still water at the actor's height: things below the surface are pushed up
